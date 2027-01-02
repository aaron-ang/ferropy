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
        let target = support::target();
        let frozen_dir = target.join("frozen");
        let cache = frozen_dir.join(format!("runtime-args-{:016x}.json", runtime_fingerprint()));
        if let Some(args) = cached_runtime_args(&cache) {
            return args;
        }
        fs::create_dir_all(&frozen_dir).unwrap();
        let lock = File::create(target.join("runtime.lock")).unwrap();
        lock.lock().unwrap();
        if let Some(args) = cached_runtime_args(&cache) {
            return args;
        }
        let mut cargo = Command::new(env!("CARGO"));
        cargo.env("CARGO_TARGET_DIR", &target).args([
            "build",
            "--locked",
            "--offline",
            "--message-format=json",
            "-p",
            "ferropy-runtime",
        ]);
        let mut args = vec![
            format!("--edition={}", ferropy::RUST_EDITION),
            "-Ccodegen-units=1".to_owned(),
        ];
        if optimized() {
            cargo.arg("--release");
            args.push("-Copt-level=3".to_owned());
        }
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
        let temporary = cache.with_extension(format!("{}.tmp", process::id()));
        fs::write(&temporary, serde_json::to_vec(&args).unwrap()).unwrap();
        let _ = fs::rename(&temporary, &cache);
        args
    })
}

fn cached_runtime_args(cache: &Path) -> Option<Vec<String>> {
    let bytes = fs::read(cache).ok()?;
    let args: Vec<String> = serde_json::from_slice(&bytes).ok()?;
    let has_extern = args
        .iter()
        .filter_map(|arg| arg.strip_prefix("--extern=ferropy_runtime="))
        .any(|path| Path::new(path).exists());
    has_extern.then_some(args)
}

// Hash the workspace inputs that affect `ferropy-runtime`'s compiled rlib and
// `rustc` link arguments, so parallel nextest processes can reuse the frozen
// arguments without spawning `cargo build` behind `runtime.lock`.
fn runtime_fingerprint() -> u64 {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut hasher = DefaultHasher::new();
    ferropy::RUST_EDITION.hash(&mut hasher);
    optimized().hash(&mut hasher);
    env!("CARGO").hash(&mut hasher);
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    rustc.hash(&mut hasher);
    if let Ok(output) = Command::new(&rustc).arg("-vV").output() {
        output.stdout.hash(&mut hasher);
    }
    env::var_os("RUSTFLAGS").hash(&mut hasher);
    env::var_os("CARGO_ENCODED_RUSTFLAGS").hash(&mut hasher);
    for relative in [
        "Cargo.toml",
        "Cargo.lock",
        "crates/ferropy/runtime",
        "crates/ferropy-runtime",
    ] {
        hash_tree(&workspace.join(relative), &mut hasher);
    }
    hasher.finish()
}

fn hash_tree(path: &Path, hasher: &mut DefaultHasher) {
    if path.is_file() {
        path.file_name().hash(hasher);
        if let Ok(bytes) = fs::read(path) {
            bytes.hash(hasher);
        }
        return;
    }
    let Ok(entries) = fs::read_dir(path) else {
        return;
    };
    let mut children: Vec<_> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    children.sort();
    for child in children {
        if child.file_name().is_some_and(|name| name == "target") {
            continue;
        }
        hash_tree(&child, hasher);
    }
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
