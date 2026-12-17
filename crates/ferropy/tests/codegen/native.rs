//! Compile generated Rust against the runtime, once per distinct program.

use std::{
    collections::HashMap,
    env,
    fs::{self, File},
    hash::{DefaultHasher, Hash as _, Hasher as _},
    path::{Path, PathBuf},
    process::{self, Command},
    sync::{Arc, Mutex, OnceLock},
};

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::{ToTokens as _, format_ident};
use serde_json::Value;
use syn::{
    Expr, Item, Macro, parse_quote,
    visit_mut::{self, VisitMut},
};
use tempfile::TempDir;

use crate::support::{self, RELEASES, SNAPSHOT_RELEASE};

// FERROPY_OPTIMIZED=1 builds generated programs and the runtime with
// optimizations, without rebuilding the compiler in release mode.
pub fn optimized() -> bool {
    env::var_os("FERROPY_OPTIMIZED").is_some_and(|value| value == "1")
}

// The `rustc` arguments that link the runtime, built once per test run.
//
// Differential tests compile generated code with `rustc` directly rather
// than through `ferropy build`: Cargo locks a target directory for each
// build, so tests sharing one would build one at a time. The command tests
// below cover the Cargo build.
//
// Every build, even one with nothing to compile, rewrites the runtime's
// library in the target directory, by copying it on macOS. Test processes
// build one at a time and link a copy named by its contents, which no
// later build touches, so `rustc` never reads a half-written library.
pub fn runtime_args() -> &'static [String] {
    static ARGS: OnceLock<Vec<String>> = OnceLock::new();
    ARGS.get_or_init(|| {
        let mut cargo = Command::new(env!("CARGO"));
        cargo.env("CARGO_TARGET_DIR", support::target()).args([
            "build",
            "--locked",
            "--offline",
            "--message-format=json",
            "-p",
            "ferropy-runtime",
        ]);
        let mut args = vec!["--edition=2024".to_owned()];
        if optimized() {
            cargo.arg("--release");
            args.push("-Copt-level=3".to_owned());
        }
        let target = support::target();
        fs::create_dir_all(&target).unwrap();
        let lock = File::create(target.join("runtime.lock")).unwrap();
        lock.lock().unwrap();
        for line in support::stdout(&mut cargo).lines() {
            let message: Value = serde_json::from_str(line).unwrap();
            let Some(files) = message["filenames"].as_array() else {
                continue;
            };
            for file in files
                .iter()
                .filter_map(Value::as_str)
                .filter(|f| Path::new(f).extension().is_some_and(|ext| ext == "rlib"))
            {
                // A crate linking a compiled library finds the runtime through
                // `-L`, not `--extern`.
                let library = if message["target"]["name"] == "ferropy_runtime" {
                    let library = frozen(Path::new(file));
                    args.push(format!("--extern=ferropy_runtime={}", library.display()));
                    library
                } else {
                    PathBuf::from(file)
                };
                let dir = library.parent().unwrap();
                args.push(format!("-Ldependency={}", dir.display()));
            }
        }
        args
    })
}

// A copy of `library` that no build rewrites.
fn frozen(library: &Path) -> PathBuf {
    let bytes = fs::read(library).unwrap();
    let mut hasher = DefaultHasher::new();
    bytes.hash(&mut hasher);
    let dir = support::target().join("frozen");
    fs::create_dir_all(&dir).unwrap();
    let copy = dir.join(format!("libferropy_runtime-{:016x}.rlib", hasher.finish()));
    if !copy.exists() {
        let temporary = copy.with_extension(format!("{}.tmp", process::id()));
        fs::write(&temporary, bytes).unwrap();
        fs::rename(&temporary, &copy).unwrap();
    }
    copy
}

// The compiled binary for generated Rust, set to run as `python`.
pub fn native(rust: &str, python: &str) -> Command {
    let mut command = Command::new(compile(rust, python));
    command.env("FERROPY_PYTHON", python);
    command
}

// Compile generated Rust for `python` once per distinct source in a test
// run.
fn compile(rust: &str, python: &str) -> PathBuf {
    type Binaries = Mutex<HashMap<String, Arc<OnceLock<PathBuf>>>>;
    static STATE: OnceLock<(TempDir, Binaries)> = OnceLock::new();
    let rust = any_release(rust, python);
    let rust = rust.as_str();
    let (dir, binaries) = STATE.get_or_init(|| (support::tempdir(), Mutex::default()));
    let (index, compiled) = {
        let mut binaries = binaries.lock().unwrap();
        let index = binaries.len();
        (
            index,
            Arc::clone(binaries.entry(rust.to_owned()).or_default()),
        )
    };
    compiled
        .get_or_init(|| {
            let source = dir.path().join(format!("program{index}.rs"));
            let output = dir.path().join(support::exe(&format!("program{index}")));
            fs::write(&source, rust).unwrap();
            support::stdout(
                Command::new("rustc")
                    .args(runtime_args())
                    .arg(&source)
                    .arg("-o")
                    .arg(&output),
            );
            output
        })
        .clone()
}

// Replace the release constant, which must name `python`, with a static
// read from `FERROPY_PYTHON`, so programs that differ only in the release
// share one binary.
fn any_release(rust: &str, python: &str) -> String {
    let mut file = syn::parse_file(rust).unwrap();
    let Some(constant) = file
        .items
        .iter_mut()
        .find(|item| matches!(item, Item::Const(constant) if constant.ident == "PYTHON"))
    else {
        assert!(
            !mentions_python(rust.parse().unwrap()),
            "the release constant moved:\n{rust}"
        );
        return rust.to_owned();
    };
    let Item::Const(emitted) = &*constant else {
        unreachable!()
    };
    let variant = format_ident!("V{}", python.replace('.', "_"));
    assert_eq!(
        emitted.expr.to_token_stream().to_string(),
        quote::quote!(rt::Python::#variant).to_string(),
        "the release constant names another release than {python}:\n{rust}"
    );
    let arms = RELEASES.iter().map(|release| {
        let variant = format_ident!("V{}", release.replace('.', "_"));
        quote::quote!(Ok(#release) => rt::Python::#variant,)
    });
    *constant = parse_quote! {
        static PYTHON: std::sync::LazyLock<rt::Python> = std::sync::LazyLock::new(|| {
            match std::env::var("FERROPY_PYTHON").as_deref() {
                #(#arms)*
                release => panic!("FERROPY_PYTHON names no release: {release:?}"),
            }
        });
    };
    Dereference.visit_file_mut(&mut file);
    prettyplease::unparse(&file)
}

// Read the static where the constant was used.
struct Dereference;

impl VisitMut for Dereference {
    fn visit_expr_mut(&mut self, expr: &mut Expr) {
        if let Expr::Path(path) = expr
            && path.qself.is_none()
            && path.path.is_ident("PYTHON")
        {
            *expr = parse_quote!((*PYTHON));
            return;
        }
        visit_mut::visit_expr_mut(self, expr);
    }

    fn visit_macro_mut(&mut self, mac: &mut Macro) {
        mac.tokens = dereference(mac.tokens.clone());
    }
}

// syn leaves macro arguments as tokens, so rewrite them there.
fn dereference(tokens: TokenStream) -> TokenStream {
    tokens
        .into_iter()
        .map(|token| match token {
            TokenTree::Ident(ident) if ident == "PYTHON" => {
                TokenTree::Group(Group::new(Delimiter::Parenthesis, quote::quote!(*PYTHON)))
            }
            TokenTree::Group(group) => {
                let mut inner = Group::new(group.delimiter(), dereference(group.stream()));
                inner.set_span(group.span());
                TokenTree::Group(inner)
            }
            token => token,
        })
        .collect()
}

// Whether an identifier, not a literal or comment, names `PYTHON`.
fn mentions_python(tokens: TokenStream) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => ident == "PYTHON",
        TokenTree::Group(group) => mentions_python(group.stream()),
        _ => false,
    })
}

#[test]
fn any_release_ignores_string_contents() {
    let rust = "fn main() {\n    println!(\"PYTHON\");\n}\n";
    assert_eq!(any_release(rust, SNAPSHOT_RELEASE), rust);
}

#[test]
#[should_panic(expected = "the release constant names another release")]
fn any_release_rejects_another_release() {
    let [emitted, requested, ..] = RELEASES;
    let variant = emitted.replace('.', "_");
    let rust = format!("const PYTHON: rt::Python = rt::Python::V{variant};\n");
    any_release(&rust, requested);
}
