//! Compile generated Rust against the runtime, once per distinct program in
//! a directory.

use std::{
    env,
    fs::{self, File},
    hash::{DefaultHasher, Hash as _, Hasher as _},
    path::{Path, PathBuf},
    process::{self, Command},
    sync::OnceLock,
};

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::{ToTokens as _, format_ident};
use serde_json::Value;
use syn::{
    Expr, Item, Macro, parse_quote,
    visit_mut::{self, VisitMut},
};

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
        let mut args = vec![format!("--edition={}", ferropy::RUST_EDITION)];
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
                // A dependency that is a procedural macro is a dynamic library.
                .filter(|f| {
                    Path::new(f).extension().is_some_and(|ext| {
                        matches!(ext.to_str(), Some("rlib" | "so" | "dylib" | "dll"))
                    })
                })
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

// The compiled binary for generated Rust, set to run as `python`, built in
// `dir`.
pub fn native(dir: &Path, rust: &str, python: &str) -> Command {
    let mut command = Command::new(compile(dir, rust, python));
    command.env("FERROPY_PYTHON", python);
    command
}

// Compile generated Rust for `python` in `dir`, once per distinct source, so
// the releases of one program share a binary.
fn compile(dir: &Path, rust: &str, python: &str) -> PathBuf {
    let rust = any_release(rust, python);
    let mut hasher = DefaultHasher::new();
    rust.hash(&mut hasher);
    let name = format!("native-{:016x}", hasher.finish());
    let output = dir.join(support::exe(&name));
    if !output.exists() {
        let source = dir.join(format!("{name}.rs"));
        fs::write(&source, rust).unwrap();
        support::stdout(
            Command::new("rustc")
                .args(runtime_args())
                .arg(&source)
                .arg("-o")
                .arg(&output),
        );
    }
    output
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
    map_tokens(tokens, &mut |token| match token {
        TokenTree::Ident(ident) if ident == "PYTHON" => {
            TokenTree::Group(Group::new(Delimiter::Parenthesis, quote::quote!(*PYTHON)))
        }
        token => token,
    })
}

pub fn map_tokens(
    tokens: TokenStream,
    transform: &mut impl FnMut(TokenTree) -> TokenTree,
) -> TokenStream {
    tokens
        .into_iter()
        .map(|token| {
            let token = match token {
                TokenTree::Group(group) => {
                    let mut inner =
                        Group::new(group.delimiter(), map_tokens(group.stream(), transform));
                    inner.set_span(group.span());
                    TokenTree::Group(inner)
                }
                token => token,
            };
            transform(token)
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
