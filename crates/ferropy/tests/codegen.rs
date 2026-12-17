#[path = "codegen/corpus.rs"]
mod corpus;
#[path = "codegen/cycles.rs"]
mod cycles;
#[path = "codegen/library.rs"]
mod library;
#[path = "codegen/repr.rs"]
mod repr;
mod support;

use std::{
    collections::HashMap,
    env,
    ffi::OsStr,
    fmt::Write as _,
    fs::{self, File},
    hash::{DefaultHasher, Hash as _, Hasher as _},
    path::{Path, PathBuf},
    process::{self, Command, Output},
    sync::{Arc, Mutex, OnceLock},
};

use indoc::indoc;
use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};
use quote::format_ident;
use serde_json::Value;
use syn::{
    Expr, Item, Macro, parse_quote,
    visit_mut::{self, VisitMut},
};
use tempfile::TempDir;

// Every differential test runs against each supported CPython release. The
// first one also provides the source snapshot.
const PYTHONS: [&str; 5] = ["3.12", "3.11", "3.13", "3.14", "3.15"];

// A program's modules by path, entry file first.
type Files<'a> = [(&'a str, &'a str)];

// FERROPY_OPTIMIZED=1 builds generated programs and the runtime with
// optimizations, without rebuilding the compiler in release mode.
fn optimized() -> bool {
    env::var_os("FERROPY_OPTIMIZED").is_some_and(|value| value == "1")
}

// The CLI in `dir` with the tests' profile.
fn ferropy(dir: &Path, command: &str) -> Command {
    let mut ferropy = support::ferropy(dir);
    ferropy.arg(command);
    if !optimized() && command != "check" {
        ferropy.arg("--debug");
    }
    ferropy
}

// Write `files` to `dir` and check the entry file, which writes its Cargo
// package without compiling it.
fn check(dir: &Path, files: &Files, python: &str) -> Output {
    for (path, source) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    ferropy(dir, "check")
        .args([
            "--output-format",
            "concise",
            "--python-version",
            python,
            files[0].0,
        ])
        .output()
        .unwrap()
}

// A rejected program writes nothing.
fn check_rejected(files: &Files, python: &str) -> Output {
    let dir = support::tempdir();
    let output = check(dir.path(), files, python);
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && output.stdout.is_empty(),
        "{files:?}\n{error}"
    );
    assert!(
        !dir.path().join(".ferropy").exists(),
        "a rejected program wrote files: {error}"
    );
    output
}

fn run(command: &mut Command) -> String {
    let output = command.output().unwrap();
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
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
fn runtime_args() -> &'static [String] {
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
        for line in run(&mut cargo).lines() {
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
fn native(rust: &str, python: &str) -> Command {
    let mut command = Command::new(compile(rust));
    command.env("FERROPY_PYTHON", python);
    command
}

// Compile generated Rust once per distinct source in a test run.
fn compile(rust: &str) -> PathBuf {
    type Binaries = Mutex<HashMap<String, Arc<OnceLock<PathBuf>>>>;
    static STATE: OnceLock<(TempDir, Binaries)> = OnceLock::new();
    let rust = any_release(rust);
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
            let output = dir.path().join(binary(&format!("program{index}")));
            fs::write(&source, rust).unwrap();
            run(Command::new("rustc")
                .args(runtime_args())
                .arg(&source)
                .arg("-o")
                .arg(&output));
            output
        })
        .clone()
}

// Replace the release constant with a static read from `FERROPY_PYTHON`, so
// programs that differ only in the release share one binary.
fn any_release(rust: &str) -> String {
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
    let arms = PYTHONS.iter().map(|release| {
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
    assert_eq!(any_release(rust), rust);
}

fn execute(source: &str, python: &str) -> (String, Output, Output) {
    execute_program(&[("input.py", source)], python)
}

fn execute_program(files: &Files, python: &str) -> (String, Output, Output) {
    execute_with(files, python, cpython)
}

fn execute_with(
    files: &Files,
    python: &str,
    run_python: impl FnOnce(&str, &Path) -> Output,
) -> (String, Output, Output) {
    let dir = support::test_dir();
    let entry = Path::new(files[0].0);
    let package = dir.join(entry.parent().unwrap());
    let name = entry.file_stem().unwrap().to_str().unwrap();
    let output = check(&dir, files, python);
    assert!(
        output.status.success(),
        "{files:?}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let expected = run_python(python, &dir.join(entry));

    let rust = fs::read_to_string(package.join(".ferropy").join(name).join("src/main.rs")).unwrap();
    let native = native(&rust, python).output().unwrap();
    (rust, expected, native)
}

fn binary(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

// Expected output as CPython writes it in text mode, with the platform's line
// ends.
fn text_mode(expected: &str) -> String {
    if cfg!(windows) {
        expected.replace('\n', "\r\n")
    } else {
        expected.to_owned()
    }
}

fn cpython(version: &str, script: &Path) -> Output {
    cpython_command(version, script)
        .output()
        .unwrap_or_else(|error| panic!("CPython {version} must be installed: {error}"))
}

// The command that runs `script` with CPython `version`. Windows has no
// `pythonX.Y` commands, so its launcher picks the release. Native programs
// write UTF-8, which CPython on Windows writes only in its UTF-8 mode.
fn cpython_command(version: &str, script: impl AsRef<OsStr>) -> Command {
    let mut python = if cfg!(windows) {
        let mut python = Command::new("py");
        python.arg(format!("-{version}"));
        python
    } else {
        Command::new(format!("python{version}"))
    };
    python.env("PYTHONUTF8", "1").arg(script);
    python
}

fn compare_error(source: &str, class: &str) {
    compare_program_error(&[("input.py", source)], class);
}

fn compare_program_error(files: &Files, class: &str) {
    for version in PYTHONS {
        let (_, python, native) = execute_program(files, version);
        assert_eq!(native.stdout, python.stdout, "{files:?} on {version}");
        for output in [python, native] {
            let message = String::from_utf8(output.stderr).unwrap();
            assert!(
                !output.status.success() && !message.contains("panicked"),
                "{message}"
            );
            assert!(
                message
                    .lines()
                    .last()
                    .unwrap()
                    .starts_with(&format!("{class}:")),
                "{version}: {message}"
            );
        }
    }
}

// Compare stdout, the exit status and the final stderr line, which holds
// any exception and its message, on every release.
fn compare_messages(source: &str) {
    for version in PYTHONS {
        let (_, python, native) = execute(source, version);
        assert_eq!(native.stdout, python.stdout, "{source} on {version}");
        assert_eq!(
            native.status.success(),
            python.status.success(),
            "{source} on {version}"
        );
        let [python, native] = [python, native].map(|output| {
            let error = String::from_utf8(output.stderr).unwrap();
            assert!(!error.contains("panicked"), "{error}");
            error.lines().last().unwrap_or_default().to_owned()
        });
        assert_eq!(native, python, "{source} on {version}");
    }
}

fn compare(snapshot: &str, source: &str, expected: &str) {
    let outputs = PYTHONS.map(|version| (version, expected));
    compare_versions(snapshot, source, &outputs);
}

// Compare each release's stdout with its own expectation. The first entry's
// source becomes the snapshot.
fn compare_versions(snapshot: &str, source: &str, outputs: &[(&str, &str)]) {
    compare_outputs(snapshot, &[("input.py", source)], outputs);
}

// Compare a program of several modules on every release. The snapshot
// labels each module with its path.
fn compare_program(snapshot: &str, files: &Files, expected: &str) {
    let outputs = PYTHONS.map(|version| (version, expected));
    compare_outputs(snapshot, files, &outputs);
}

fn compare_outputs(snapshot: &str, files: &Files, outputs: &[(&str, &str)]) {
    let mut rust = None;
    for &(version, expected) in outputs {
        let (code, python, native) = execute_program(files, version);
        for output in [python, native] {
            assert!(
                output.status.success(),
                "{files:?} on {version}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                text_mode(expected),
                "{files:?} on {version}"
            );
        }
        rust.get_or_insert(code);
    }
    let rust = rust.unwrap();

    let mut translation = String::new();
    for (path, source) in files {
        let source = source.strip_suffix('\n').unwrap_or(source);
        if files.len() == 1 {
            write!(translation, "```python\n{source}\n```\n\n").unwrap();
        } else {
            write!(translation, "```python\n# {path}\n{source}\n```\n\n").unwrap();
        }
    }
    let rust_source = rust.strip_suffix('\n').unwrap_or(&rust);
    write!(translation, "```rust\n{rust_source}\n```").unwrap();
    insta::assert_snapshot!(snapshot, translation);
}

fn reject_program(files: &Files) -> String {
    let output = check_rejected(files, PYTHONS[0]);
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(!error.contains("internal error"), "{error}");
    // tests/diagnostics.rs covers the fallback notes.
    support::errors(&error)
}

fn reject(source: &str, reason: &str) {
    let output = check_rejected(&[("input.py", source)], PYTHONS[0]);
    let error = String::from_utf8(output.stderr).unwrap();
    // Every rejection fails in validation, never as an emitter failure.
    assert!(!error.contains("internal error"), "{error}");
    let mut position = error
        .split_once("input.py:")
        .unwrap_or_else(|| panic!("{error}"))
        .1
        .split(':');

    for _ in 0..2 {
        assert!(
            position.next().unwrap().parse::<usize>().unwrap() > 0,
            "{error}"
        );
    }
    assert!(error.contains(reason), "{error}");
}

#[test]
fn smoke() {
    compare(
        "assignment",
        indoc! {"
            n = 7
            print(n)
        "},
        "7\n",
    );
    reject(
        indoc! {"
            print(1)
            print(missing)
        "},
        "unresolved-reference",
    );
}

#[test]
fn scalars() {
    compare(
        "string_reuse",
        indoc! {"
            def echo(s: str) -> str:
                return s
            s = 'café'
            print(echo(s) + s)
        "},
        "cafécafé\n",
    );
    compare(
        "string_append",
        indoc! {"
            def build(n: int) -> str:
                s = ''
                for i in range(n):
                    s = s + 'é,'
                    s += 'x'
                return s
            def double(s: str) -> str:
                t = s
                s = s + s
                s += s[0]
                return t + '|' + s
            prefix = 'a'
            alias = prefix
            prefix += 'b'
            prefix = prefix + alias
            print(build(2), double('ab'), prefix, alias)
            GREETING = 'hi'
            def greet() -> str:
                return GREETING
            GREETING = GREETING + '!'
            print(greet())
        "},
        indoc! {"
            é,xé,x ab|ababa aba a
            hi!
        "},
    );
    compare(
        "float_widening",
        indoc! {"
            def half(x: float) -> float:
                return x / 2
            print(half(5))
            print(3 / 2)
        "},
        indoc! {"
            2.5
            1.5
        "},
    );
    compare(
        "arithmetic_precedence",
        indoc! {"
            print(2 + 3 * 4 == 14)
            print(not False)
        "},
        indoc! {"
            True
            True
        "},
    );
    reject(
        indoc! {"
            def f(x):
                return x
        "},
        "unannotated",
    );
}

#[test]
fn branches() {
    compare("fibonacci", include_str!("fixtures/fib.py"), "89\n");
    compare(
        "short_circuit_and",
        indoc! {"
            def noisy() -> bool:
                print(1)
                return True
            print(False and noisy())
        "},
        "False\n",
    );
    compare(
        "elif",
        indoc! {"
            if False:
                print(1)
            elif True:
                print(2)
            else:
                print(3)
        "},
        "2\n",
    );
}

#[test]
fn loops() {
    compare(
        "while_countdown",
        indoc! {"
            n = 3
            while n > 0:
                n = n - 1
            print(n)
        "},
        "0\n",
    );
    compare(
        "range_bound_once",
        indoc! {"
            def end() -> int:
                print(9)
                return 3
            for i in range(end()):
                print(i)
        "},
        indoc! {"
            9
            0
            1
            2
        "},
    );
    compare(
        "descending_range",
        indoc! {"
            for i in range(3, 1):
                print(i)
            for i in range(4, 0, -2):
                print(i)
        "},
        indoc! {"
            4
            2
        "},
    );
    compare(
        "wide_range",
        indoc! {"
            for i in range(9223372036854775806, 9223372036854775809):
                print(i)
            for i in range(-9223372036854775808, -9223372036854775811, -2):
                print(i)
        "},
        indoc! {"
            9223372036854775806
            9223372036854775807
            9223372036854775808
            -9223372036854775808
            -9223372036854775810
        "},
    );
    reject(
        indoc! {"
            for i in range(0, 3, 0):
                print(i)
        "},
        "zero",
    );
}

#[test]
fn dict_views_reject_targets_without_types() {
    reject(
        indoc! {"
            def f() -> None:
                d = {}
                for k in d.keys():
                    pass
        "},
        "`k` has type Unknown",
    );
    reject(
        indoc! {"
            def f() -> None:
                d = {}
                for v in d.values():
                    pass
        "},
        "`v` has type Unknown",
    );
    reject(
        indoc! {"
            def f() -> None:
                d = {}
                for k, v in d.items():
                    pass
        "},
        "`k` has type Unknown",
    );
}

#[test]
fn dict_views_keep_typed_targets() {
    compare(
        "dict_view_targets",
        indoc! {"
            def show(d: dict[str, int], pairs: dict[str, tuple[int, int]]) -> None:
                for k, v in d.items():
                    print(k, v)
                for item in d.items():
                    print(item)
                for k, pair in pairs.items():
                    a, b = pair
                    print(k, a + b)


            show({'x': 1, 'y': 2}, {'p': (3, 4)})
        "},
        indoc! {"
            x 1
            y 2
            ('x', 1)
            ('y', 2)
            p 7
        "},
    );
}

#[test]
fn numeric_edges() {
    compare(
        "numeric_edges",
        indoc! {"
            print(1e-5)
            print(1e20)
            print(9007199254740993 == 9007199254740992.0)
            print(9007199254740992.0 < 9007199254740993)
            print(9007199254740993 / 3)
            print(0 / -1)
        "},
        indoc! {"
            1e-05
            1e+20
            False
            True
            3002399751580331.0
            -0.0
        "},
    );
}

#[test]
fn signed_bounds() {
    compare(
        "signed_bounds",
        indoc! {"
            print(-9223372036854775808)
            for i in range(9223372036854775806, 9223372036854775807, 2):
                print(i)
        "},
        indoc! {"
            -9223372036854775808
            9223372036854775806
        "},
    );
}

#[test]
fn constant_returns() {
    compare(
        "constant_returns",
        indoc! {"
            def f() -> int:
                if True:
                    return g()
            def g() -> int:
                while True:
                    return 3
            print(f())
        "},
        "3\n",
    );
}

#[test]
fn local_bindings() {
    compare(
        "loop_accumulator",
        indoc! {"
            def total(n: int) -> int:
                s = 0
                for i in range(n):
                    s += i
                return s
            print(total(5))
        "},
        "10\n",
    );
    compare(
        "rust_keyword",
        indoc! {"
            if True:
                match = 1
            print(match)
        "},
        "1\n",
    );
    compare(
        "branch_local",
        indoc! {"
            def pick(b: bool) -> str:
                if b:
                    return 'a'
                else:
                    x = 'b'
                return x
            print(pick(False))
        "},
        "b\n",
    );
}

#[test]
fn annotated_initializer_keeps_its_value_type() {
    compare(
        "annotated_initializer",
        indoc! {"
            x: float = 3
            print(x)
            print(-x + 1)
        "},
        indoc! {"
            3
            -2
        "},
    );
}

#[test]
fn rejects_unsupported_code_before_writing_output() {
    reject(
        indoc! {"
            print(1)
            import json
        "},
        "importing `json` from outside the source root is not supported yet",
    );
    reject(
        indoc! {"
            def f(x: list[int] = []) -> int:
                return len(x)
        "},
        "default other than a literal constant is not supported yet",
    );
    reject(
        indoc! {"
            for i in range(0):
                print(i)
            print(i)
        "},
        "unresolved-reference",
    );
    reject(
        indoc! {"
            while False:
                print(1)
            else:
                print(2)
        "},
        "`else` clause on a loop",
    );
    // A module value is rejected even where it only receives a method call.
    reject(
        "__import__('math').floor(1.5)\n",
        "`__import__('math')` has type <module 'math'>",
    );
}

#[test]
fn assignment_after_partial_branch() {
    compare(
        "partial_branch_assignment",
        indoc! {"
            def f(b: bool) -> int:
                if b:
                    n = 1
                n = 2
                return n
            print(f(False))
        "},
        "2\n",
    );
}

#[test]
fn shadowed_builtins_and_loop_scope() {
    compare(
        "shadowed_print",
        indoc! {"
            def print(x: int) -> int:
                return x
            print(1)
        "},
        "",
    );
    reject(
        indoc! {"
            def range(n: int) -> str:
                return 'a'
            for i in range(2):
                print(i)
        "},
        "iterating over a `str` is not supported yet",
    );
    reject(
        indoc! {"
            for i in range(2):
                print(i)
            print(i)
        "},
        "unbound",
    );
    compare(
        "minimum_range_step",
        indoc! {"
            for i in range(2, -2, -9223372036854775808):
                print(i)
        "},
        "2\n",
    );
}

#[test]
fn short_circuit_and_nested_loops() {
    compare(
        "nested_loops",
        indoc! {"
            def noisy() -> bool:
                print(42)
                return True
            print(True or noisy())
            for i in range(2):
                for j in range(1, 3):
                    print(i * 10 + j)
        "},
        indoc! {"
            True
            1
            2
            11
            12
        "},
    );
}

#[test]
fn runtime_errors() {
    compare_error(
        indoc! {"
            def divide(x: int) -> float:
                print(x)
                return 1 / x
            print(divide(0))
        "},
        "ZeroDivisionError",
    );
    compare_error("print(round(1e999))\n", "OverflowError");
    compare_error(
        "x = 1\nfor i in range(4300):\n    x = x * 10\nprint(len('ok'))\nprint(x)\n",
        "ValueError",
    );
    compare_error("print(round(1e999 - 1e999))\n", "ValueError");
    compare_error(
        &format!("print(1{} / 1)\n", "0".repeat(400)),
        "OverflowError",
    );
}

// Releases before 3.14 name the operator and operand type in the message.
#[test]
fn zero_division_messages() {
    let big = format!("1{}", "0".repeat(30));
    for expr in [
        "1 / zero",
        "1 // zero",
        "1 % zero",
        &format!("{big} // zero"),
        &format!("{big} % zero"),
        "True / False",
        "True // False",
        "True % False",
        "1.0 / fzero",
        "2.5 // fzero",
        "2.5 % fzero",
        "1.0 / zero",
        "2.5 // zero",
        "2.5 % zero",
        "1 / fzero",
        "1 // fzero",
        "1 % fzero",
        "2.5 % False",
        "True % fzero",
        "2j / zero",
        "1 / 0j",
    ] {
        compare_messages(&format!("zero = 0\nfzero = 0.0\nprint({expr})\n"));
    }
}

#[test]
fn promoted_integers() {
    compare(
        "promotion",
        indoc! {"
            def inc(n: int) -> int:
                return n + 1
            x = 9223372036854775807
            x += 1
            print(x)
            print(-(-9223372036854775808))
            print(inc(x) * 2 - 1)
            print(0x1_0000_0000_0000_0000)
            print(18446744073709551617 > 18446744073709551616.0)
            for i in range(x, x + 2):
                print(i)
            x = inc(x)
            x += inc(x)
            print(x)
        "},
        indoc! {"
            9223372036854775808
            9223372036854775808
            18446744073709551617
            18446744073709551616
            True
            9223372036854775808
            9223372036854775809
            18446744073709551619
        "},
    );
}

#[test]
fn floor_and_round() {
    compare(
        "floor_and_round",
        indoc! {"
            print(-7 // 3)
            print(-7 % 3)
            print(7 // -3)
            print(7 % -3)
            print(-7 // -3)
            print(-9223372036854775808 // -1)
            print(-9223372036854775808 % -1)
            print(-9223372036854775808 % 3)
            print(9223372036854775807 % -2)
            print(1.0 // 0.1)
            print(4.0 % -2)
            print(-1 % 2.5)
            print(round(2.5))
            print(round(-3.5))
            print(round(2.675, 2))
            print(round(25, -1))
            print(round(-35.0, -1))
        "},
        "-3\n2\n-3\n-2\n2\n9223372036854775808\n0\n1\n-1\n9.0\n-0.0\n1.5\n2\n-4\n2.67\n20\n-40.0\n",
    );
}

#[test]
fn numeric_annotations() {
    compare(
        "numeric_annotations",
        indoc! {"
            def integer(x: int) -> int:
                return x
            def real(x: float) -> float:
                return x
            def identity(z: complex) -> complex:
                return z
            print(identity(real(integer(True))))
            print(identity(1))
            print(identity(1.5))
            print(identity(1 + 2j))
            print(real(2) + 1)
            print(identity(2j) * 3)
        "},
        "True\n1\n1.5\n(1+2j)\n3\n6j\n",
    );
}

// An `int` parameter takes `PyInt` until a caller, a default or its own body
// can give it a `bool`, including through another parameter. A `float`
// parameter keeps an `int` argument's kind.
#[test]
fn int_parameters_stay_exact_until_a_bool_reaches_them() {
    compare(
        "exact_int_parameters",
        indoc! {r#"
            def show(x: int) -> str:
                return f"{x} {x + 1}"


            def inner(x: int) -> int:
                print(x)
                return x


            def outer(y: int) -> int:
                return inner(y)


            def default(x: int = True) -> int:
                return inner(x)


            def rebind(x: int) -> None:
                if x > 0:
                    x = True
                print(x)


            def countdown(n: int) -> int:
                print(n)
                if n <= 0:
                    return 0
                return down(n - 1)


            def down(n: int) -> int:
                return countdown(n)


            def twice(x: int) -> int:
                return x * 2


            def same(x: float) -> float:
                return x


            def half(x: float) -> float:
                return x / 2


            print(show(True), show(2))
            outer(True)
            default()
            default(5)
            rebind(5)
            rebind(-1)
            countdown(True)
            print(twice(21))
            b: int = False
            print(show(b))
            xs: list[int] = [True, 2]
            for v in xs:
                print(show(v))
            print(same(3), same(3.0), half(5), half(True))
        "#},
        indoc! {"
            True 2 2 3
            True
            True
            5
            True
            -1
            True
            0
            42
            False 1
            True 2
            2 3
            3 3.0 2.5 0.5
        "},
    );
}

#[test]
fn complex_numbers() {
    for expr in ["1j < 2", "1j % 2", "1j // 2"] {
        reject(&format!("print({expr})\n"), "unsupported-operator");
    }
    compare(
        "complex",
        indoc! {"
            z = complex(3, 4)
            print(z.real)
            print(z.imag)
            print(z.conjugate())
            print(abs(z))
            print((1 + 2j) * (3 - 4j))
            print((1 + 2j) / (3 - 4j))
            print(2j == complex(0, 2))
            print(-0j)
            print(complex(-0.0, -0.0))
            print(complex(1e300, 1e-6))
            print(complex(1e999, 1e999 - 1e999))
        "},
        "3.0\n4.0\n(3-4j)\n5.0\n(11+2j)\n(-0.2+0.4j)\nTrue\n(-0-0j)\n(-0-0j)\n(1e+300+1e-06j)\n(inf+nanj)\n",
    );
}

#[test]
fn unicode_strings() {
    compare(
        "unicode",
        indoc! {"
            s = 'aé🦀'
            print(len(s))
            print(s[1])
            print(s[-1])
            print(len('e\\u0301'))
        "},
        "3\né\n🦀\n2\n",
    );
    reject("print(''[0])\n", "index-out-of-bounds");
    for args in [
        "'', 0",
        "'abc', 3",
        "'abc', -4",
        "'a', 123456789012345678901234",
    ] {
        compare_error(
            &format!("def at(s: str, i: int) -> str:\n    return s[i]\nprint(at({args}))\n"),
            "IndexError",
        );
    }
}

#[test]
fn fstrings() {
    compare(
        "fstring_fields",
        indoc! {r#"
            def show(n: int, x: float, s: str) -> str:
                return f"n={n} x={x} s={s!r} {s!a} {{braces}} {n=} {x = } {s=!s} {s=:}"
            def grow(items: list[int]) -> str:
                items.append(len(items))
                return "+"
            items = [1]
            o: int | None = None
            u: int | str = 'é'
            print(show(7, 1e16, 'café'))
            print(show(-3, -0.0, "it's"))
            print(f"{items}{grow(items)}{items!r} {[1, 'é', None]!a} {(True, 0.5)!s}")
            print(f"{ {'k': 2.5} } {o} {o!r} {o=} {u} {u!r} {u!a} {None} {True}")
            print(f"plain" f" {1 + 2j} " "lit" f'{1000000000000000000000:}')
            print(f"{'nested ' + f'{3}{u!r}'}")
            print(f"")
        "#},
        indoc! {r#"
            n=7 x=1e+16 s='café' 'caf\xe9' {braces} n=7 x = 1e+16 s=café s=café
            n=-3 x=-0.0 s="it's" "it's" {braces} n=-3 x = -0.0 s=it's s=it's
            [1]+[1, 1] [1, '\xe9', None] (True, 0.5)
            {'k': 2.5} None None o=None é 'é' '\xe9' None True
            plain (1+2j) lit1000000000000000000000
            nested 3'é'

        "#},
    );
}

#[test]
fn fstring_format_specs() {
    compare(
        "fstring_specs",
        indoc! {r#"
            def ints(n: int) -> str:
                return f"{n:,}|{n:_}|{n:_x}|{n:#_b}|{n:#o}|{n:X}|{n:+08}|{n: }|{n:=+12,}|{n:*^9}|{n:e}|{n:.2%}|{n:n}|{n:d}"
            def floats(x: float) -> str:
                return f"{x:.2f}|{x:>10.3e}|{x:+,.1f}|{x:.3%}|{x:g}|{x:.12G}|{x:010}|{x:z.1f}|{x:#.0f}|{x:_}|{x:E}|{x:<9.2}|{x:n}"
            def strs(s: str) -> str:
                return f"{s:*^9}|{s:.2}|{s:>6.3s}|{s:<5}|{s:=<4}|{s!r:>8}|{s!a:^10.4}|"
            def mixed(v: int | str | float, o: int | None) -> str:
                return f"{v:>6}|{v!r:^7}|{o!r:<6}|{o!s:>5}|"
            def cplx(z: complex) -> str:
                return f"{z:>12}|{z:+}|{z: }|{z:.3}|{z:g}|{z:e}|{z:*^20.2f}|{z:n}|{z:z.1f}|{z:#}|{z:,}|{z:<10.0f}|{z:E}|{z:z}|"
            def either(v: int | complex) -> str:
                return f"{v:^10}|{v:.2f}|"
            w = 12
            p = 3
            b = True
            big = 12345678901234567890123
            num: int | float = 2.5
            val: int | str = 7
            print(ints(1234567), ints(-255), ints(0))
            print(f"{big:,} {big:_x} {big:.3e} {65:c} {0x1F600:c} {big:>{w}}")
            print(floats(3.14159), floats(-0.0), floats(2.5), floats(1e22), floats(-1e-7))
            inf = 1e999
            print(floats(inf), floats(inf - inf), floats(123456789.0))
            print(strs("héllo"), strs(""))
            print(f"{b:>5} {b:d} {b:x} {b:.1f} {b!r:>6} {b!s:^7}|")
            print(f"{num:08.3f} {num:+} {val:>4} {val:#x} {val!r:5}|")
            n = 5
            print(f"{n:{'>'}{w}}")
            print(mixed(7, 3), mixed('é', None), mixed(-0.5, 0))
            z = 1 + 2j
            print(f"{z!r:>8}|{z!s:^10}|{z!a:.3}|{2j!r:>5}|{z:^9.1f}|{z:<8}|")
            print(f"{3.14159:{'.'}{p}{'f'}} {'x':{w}} {w=:>5} {p=!r:^5}|")
            print(cplx(1 + 2j), cplx(2.5j), cplx(-1e20 - 1e-5j))
            print(cplx(complex(-0.0, -0.0)), cplx(complex(inf, inf - inf)), cplx(1234567.5 + 0j))
            print(either(3), either(-1.5j), f"{2j:+}")
        "#},
        indoc! {r"
            1,234,567|1_234_567|12_d687|0b1_0010_1101_0110_1000_0111|0o4553207|12D687|+1234567| 1234567|+  1,234,567|*1234567*|1.234567e+06|123456700.00%|1234567|1234567 -255|-255|-ff|-0b1111_1111|-0o377|-FF|-0000255|-255|-        255|**-255***|-2.550000e+02|-25500.00%|-255|-255 0|0|0|0b0|0o0|0|+0000000| 0|+          0|****0****|0.000000e+00|0.00%|0|0
            12,345,678,901,234,567,890,123 29d_42b6_4e76_7142_44cb 1.235e+22 A 😀 12345678901234567890123
            3.14| 3.142e+00|+3.1|314.159%|3.14159|3.14159|0003.14159|3.1|3.|3.14159|3.141590E+00|3.1      |3.14159 -0.00|-0.000e+00|-0.0|-0.000%|-0|-0|-0000000.0|0.0|-0.|-0.0|-0.000000E+00|-0.0     |-0 2.50| 2.500e+00|+2.5|250.000%|2.5|2.5|00000002.5|2.5|2.|2.5|2.500000E+00|2.5      |2.5 10000000000000000000000.00| 1.000e+22|+10,000,000,000,000,000,000,000.0|999999999999999983222784.000%|1e+22|1E+22|000001e+22|10000000000000000000000.0|10000000000000000000000.|1e+22|1.000000E+22|1e+22    |1e+22 -0.00|-1.000e-07|-0.0|-0.000%|-1e-07|-1E-07|-00001e-07|0.0|-0.|-1e-07|-1.000000E-07|-1e-07   |-1e-07
            inf|       inf|+inf|inf%|inf|INF|0000000inf|inf|inf|inf|INF|inf      |inf nan|       nan|+nan|nan%|nan|NAN|0000000nan|nan|nan|nan|NAN|nan      |nan 123456789.00| 1.235e+08|+123,456,789.0|12345678900.000%|1.23457e+08|123456789|123456789.0|123456789.0|123456789.|123_456_789.0|1.234568E+08|1.2e+08  |1.23457e+08
            **héllo**|hé|   hél|héllo|héllo| 'héllo'|   'h\x   | *********||      |     |====|      ''|    ''    |
                1 1 1 1.0   True  True  |
            0002.500 +2.5    7 0x7 7    |
                       5
                 7|   7   |3     |    3|      é|  'é'  |None  | None|   -0.5| -0.5  |0     |    0|
              (1+2j)|  (1+2j)  |(1+|   2j|1.0+2.0j |(1+2j)  |
            3.142 x            w=   12 p=  3  |
                  (1+2j)|(+1+2j)|( 1+2j)|(1+2j)|1+2j|1.000000e+00+2.000000e+00j|*****1.00+2.00j*****|1+2j|1.0+2.0j|(1.+2.j)|(1+2j)|1+2j      |1.000000E+00+2.000000E+00j|(1+2j)|         2.5j|+2.5j| 2.5j|2.5j|0+2.5j|0.000000e+00+2.500000e+00j|*****0.00+2.50j*****|0+2.5j|0.0+2.5j|2.5j|2.5j|0+2j      |0.000000E+00+2.500000E+00j|2.5j| (-1e+20-1e-05j)|(-1e+20-1e-05j)|(-1e+20-1e-05j)|(-1e+20-1e-05j)|-1e+20-1e-05j|-1.000000e+20-1.000000e-05j|-100000000000000000000.00-0.00j|-1e+20-1e-05j|-100000000000000000000.0+0.0j|(-1.e+20-1.e-05j)|(-1e+20-1e-05j)|-100000000000000000000-0j|-1.000000E+20-1.000000E-05j|(-1e+20-1e-05j)|
                 (-0-0j)|(-0-0j)|(-0-0j)|(-0-0j)|-0-0j|-0.000000e+00-0.000000e+00j|****-0.00-0.00j*****|-0-0j|0.0+0.0j|(-0.-0.j)|(-0-0j)|-0-0j     |-0.000000E+00-0.000000E+00j|(0+0j)|   (inf+nanj)|(+inf+nanj)|( inf+nanj)|(inf+nanj)|inf+nanj|inf+nanj|******inf+nanj******|inf+nanj|inf+nanj|(inf+nanj)|(inf+nanj)|inf+nanj  |INF+NANj|(inf+nanj)| (1234567.5+0j)|(+1234567.5+0j)|( 1234567.5+0j)|(1.23e+06+0j)|1.23457e+06+0j|1.234568e+06+0.000000e+00j|**1234567.50+0.00j**|1.23457e+06+0j|1234567.5+0.0j|(1234567.5+0.j)|(1,234,567.5+0j)|1234568+0j|1.234568E+06+0.000000E+00j|(1234567.5+0j)|
                3     |3.00| (-0-1.5j) |-0.00-1.50j| +2j
        "},
    );
}

// Python 3.11 and 3.12 convert a value after evaluating the fields of its
// spec, and later releases before them.
#[test]
fn fstring_conversion_order() {
    compare_versions(
        "fstring_conversion_order",
        indoc! {r#"
            def grow(items: list[int]) -> str:
                items.append(len(items))
                return ""
            items = [1]
            print(f"{items!r:{grow(items)}}|{items!s:{grow(items)}>12}|")
        "#},
        &[
            ("3.11", "[1, 1]|   [1, 1, 2]|\n"),
            ("3.12", "[1, 1]|   [1, 1, 2]|\n"),
            ("3.13", "[1]|      [1, 1]|\n"),
            ("3.14", "[1]|      [1, 1]|\n"),
            ("3.15", "[1]|      [1, 1]|\n"),
        ],
    );
}

#[test]
fn fstring_format_errors() {
    // Python 3.14 added grouping for the fraction.
    compare_messages("x = 1234.5678912\nprint(f'{x:,.6_f} {x:_.3,f} {x:.7_e}')\n");
    compare_messages("z = 1234.5678912 + 2j\nprint(f'{z:,.6_f} {z:._g}')\n");
    // Precisions past a float's exact expansion only add zeros.
    compare_messages(indoc! {r#"
        x = 1.5
        tiny = 5e-324
        n = 5
        print(f"{x:.70000f}", f"{tiny:.70000e}", f"{x:.70000g}", f"{n:.70000f}")
        print(f"{tiny:.1100f}", f"{0.1:.800e}")
    "#});
    let huge = format!("1{}", "0".repeat(400));
    for field in [
        "1:.2",
        "'s':d",
        "1.5:x",
        "True:s",
        "[1]:>3",
        "None:>3",
        "1:z",
        "'s':=5",
        "1:,_",
        "1:,c",
        "1114112:c",
        "-1:c",
        "1180591620717411303424:c",
        &format!("{huge}:e"),
        "1:{'99999999999999999999'}",
        "2.5:{'.'}{'99999999999999999999'}",
        "65:\x7f",
        "1:,\x7f",
        "1j:010",
        "1j:0<10",
        "1j:x=10",
        "1j:%",
        "1j:d",
        "1j:s",
        "1j:c",
        "1j:,n",
        "1j:.2147483648f",
        "1j:0.2147483648f",
        // No address space holds these widths.
        "1:4611686018427387904",
        "1:04611686018427387904",
        "'a':4611686018427387904",
        "1.5:4611686018427387904",
        "1j:4611686018427387904",
    ] {
        compare_messages(&format!("print('ok')\nprint(f\"{{{field}}}\")\n"));
    }
}

#[test]
fn scalar_builtin_shadowing() {
    compare(
        "scalar_shadowing",
        indoc! {"
            def len(x: str) -> int:
                return 7
            def complex(x: int) -> int:
                return x
            def round(x: int) -> int:
                return x + 1
            def abs(x: int) -> int:
                return x - 1
            print(len('abc'))
            print(complex(2))
            print(round(4))
            print(abs(4))
        "},
        "7\n2\n5\n3\n",
    );
}

#[test]
fn numeric_evaluation_order() {
    compare(
        "numeric_order",
        indoc! {"
        def left() -> int:
            print(1)
            return 9223372036854775807
        def right() -> int:
            print(2)
            return 1
        print(left() + right())
        print(left() / right())
        print(left() > right())
    "},
        "1\n2\n9223372036854775808\n1\n2\n9.223372036854776e+18\n1\n2\nTrue\n",
    );
    let huge = format!("1{}", "0".repeat(400));
    let source =
        format!("x = {huge}\nprint(x / x)\nprint(-1 / x)\nprint(x % -3)\nprint(x > 1e308)\n");
    for version in PYTHONS {
        let (_, python, native) = execute(&source, version);
        assert!(python.status.success() && native.status.success());
        assert_eq!(python.stdout, native.stdout, "{version}");
    }
}

#[test]
fn bool_local_widens_to_number() {
    compare(
        "bool_widening",
        indoc! {"
            x: int = True
            print(x)
            x = 2
            print(x + 1)
            print('PyInt Op Complex64')
        "},
        "True\n3\nPyInt Op Complex64\n",
    );
}

#[test]
fn mixed_complex_arithmetic_follows_the_target_release() {
    let source = indoc! {"
        def scale(z: complex, x: float) -> complex:
            return z * x
        inf = 1e999
        print(scale(complex(inf, 0), 2.0))
        print(-1.0 * 0j)
        print(1.0 + complex(-0.0, -0.0))
        print(1.0 - 0j)
        print(complex(inf, inf) / 2.0)
        print(1 / complex(inf, 0))
        print(complex(inf, inf) * complex(1, 0))
    "};
    let before = "(inf+nanj)\n(-0+0j)\n(1+0j)\n(1+0j)\n(nan+nanj)\n0j\n(nan+nanj)\n";
    let after = "(inf+0j)\n(-0-0j)\n(1-0j)\n(1-0j)\n(inf+infj)\n-0j\n(inf+infj)\n";
    compare_versions(
        "mixed_complex",
        source,
        &[
            ("3.14", after),
            ("3.11", before),
            ("3.12", before),
            ("3.13", before),
            ("3.15", after),
        ],
    );
    compare_error("print(1j / 0)\n", "ZeroDivisionError");
}

#[test]
fn rejects_unsupported_python_versions() {
    for version in ["3.10", "3.16"] {
        let output = check_rejected(&[("input.py", "print(1)\n")], version);
        let error = String::from_utf8(output.stderr).unwrap();
        assert!(error.contains("unsupported"), "{error}");
    }
}

#[test]
fn control_flow_and_print() {
    compare(
        "control_flow",
        indoc! {"
            def first_even() -> int:
                n = 0
                while True:
                    n += 1
                    if n % 2 == 0:
                        break
                return n

            def report(n: int) -> None:
                if n < 0:
                    return
                print('n', n)

            for i in range(5):
                if i == 2:
                    continue
                print(i)
            report(-1)
            report(first_even())
            print(1, 2.5, True, 'x', 1j, None)
            print()
        "},
        "0\n1\n3\n4\nn 2\n1 2.5 True x 1j None\n\n",
    );
}

#[test]
fn collection_fixtures() {
    compare(
        "bubble_sort",
        include_str!("fixtures/bubble_sort.py"),
        "[-3, 1, 2, 4, 5, 8, 9223372036854775808]\n",
    );
    compare(
        "word_count",
        include_str!("fixtures/word_count.py"),
        indoc! {"
            the 3
            quick 1
            brown 1
            fox 1
            jumps 1
            over 1
            lazy 1
            dog 1
            end 1
            {'the': 3, 'quick': 1, 'brown': 1, 'fox': 1, 'jumps': 1, 'over': 1, 'lazy': 1, 'dog': 1, 'end': 1}
            9
        "},
    );
}

#[test]
fn lists_alias_like_python() {
    compare(
        "list_aliasing",
        indoc! {"
            def push(items: list[int], value: int) -> None:
                items.append(value)

            xs = [1, 2]
            ys = xs
            push(ys, 3)
            grid = [xs, [4]]
            grid[0].append(len(xs))
            print(xs, ys, grid)
            ys = [9]
            print(xs, ys)
            flags: list[int] = [True, 2]
            print(flags, flags[0], flags[-1])
            print(xs == [1, 2, 3, 3], [1] == [1.0], (1, 'a') == (1, 'a'))
            print(3 in xs, 7 not in xs, 'b' in 'abc', [4] in grid)
        "},
        indoc! {"
            [1, 2, 3, 3] [1, 2, 3, 3] [[1, 2, 3, 3], [4]]
            [1, 2, 3, 3] [9]
            [True, 2] True 2
            True True True
            True True True True
        "},
    );
    compare(
        "loop_rebinds_iterable",
        indoc! {"
            xs = [1, 2]
            for x in xs:
                xs = [9]
                print(x)
            print(xs)
        "},
        indoc! {"
            1
            2
            [9]
        "},
    );
}

// A loop reads each number out of the list in place, while the body can
// still change the list.
#[test]
fn list_loops_read_numbers_in_place() {
    compare(
        "list_number_loops",
        indoc! {"
            xs: list[float] = [1, 2.5, True]
            for x in xs:
                print(x)
            ys = [1, 2, 3, 4]
            for y in ys:
                print(y, ys.pop())
            zs: list[int] = []
            for z in zs:
                print(z)
            for w in [100000000000000000000, -1]:
                print(w + 1)
        "},
        indoc! {"
            1
            2.5
            True
            1 4
            2 3
            100000000000000000001
            0
        "},
    );
}

#[test]
fn evaluation_order_with_mutation() {
    compare(
        "collection_evaluation_order",
        indoc! {"
            def grow(items: list[int]) -> int:
                items.append(0)
                return len(items) - 1

            def shrink(items: list[int]) -> int:
                items.pop()
                return 7

            xs: list[int] = [1, 2, 3]
            xs.append(len(xs))
            xs[0] = xs[3]
            xs[grow(xs)] = shrink(xs)
            print(xs)
            counts = {'a': 1}
            counts['a'] += 2
            nested = [[1, 2], [3]]
            nested[0][1] += 10
            print(counts, nested, nested[0].pop(0), nested)
            for x in xs:
                if len(xs) < 6:
                    xs.append(x)
            print(xs)
        "},
        indoc! {"
            [3, 2, 3, 7]
            {'a': 3} [[12], [3]] 1 [[12], [3]]
            [3, 2, 3, 7, 3, 2]
        "},
    );
}

#[test]
fn tuples_and_unpacking() {
    compare(
        "tuples",
        indoc! {"
            def swap(p: tuple[int, str]) -> tuple[str, int]:
                a, b = p
                return (b, a)

            t = swap((1, 'one'))
            print(t, t[0], t[-1], len(t), (1,), ())
            x, y = 1, 2
            x, y = y, x
            print(x, y)
            for a, b in [(1, 'p'), (2, 'q')]:
                print(a, b)
            for c, d in [[3, 4]]:
                print(c + d)
            for e, f in ['ab', 'cd']:
                print(e, f)
        "},
        indoc! {"
            ('one', 1) one 1 2 (1,) ()
            2 1
            1 p
            2 q
            7
            a b
            c d
        "},
    );
}

#[test]
fn dicts_and_split() {
    compare(
        "dicts",
        indoc! {r"
            d = {1: 'a', True: 'b', 1.0: 'c'}
            print(d)
            ages: dict[str, int] = {}
            ages['x'] = 1
            ages['y'] = 2
            print('x' in ages, 'z' in ages, len(ages), ages.get('z', 0))
            for k in ages:
                print(k)
            for v in ages.values():
                print(v)
            for k in ages.keys():
                print(k)
            print(ages == {'y': 2, 'x': 1})
            print('a b\x1cc'.split(), 'a,b,,c'.split(','))
        "},
        indoc! {"
            {1: 'c'}
            True False 2 0
            x
            y
            1
            2
            x
            y
            True
            ['a', 'b', 'c'] ['a', 'b', '', 'c']
        "},
    );
}

#[test]
fn collection_errors() {
    compare_error("xs = [1]\nprint(xs[5])\n", "IndexError");
    compare_error("xs = [1]\nxs[-2] = 0\n", "IndexError");
    compare_error("xs: list[int] = []\nxs.pop()\n", "IndexError");
    compare_error("d = {'a': 1}\nprint(d['b'])\n", "KeyError");
    compare_error(
        "d: dict[str, int] = {'a': 1}\nfor k in d:\n    d[k + 'x'] = 2\n",
        "RuntimeError",
    );
    compare_error("xs = [1, 2, 3]\na, b = xs\nprint(a, b)\n", "ValueError");
    compare_error("print('a'.split(''))\n", "ValueError");
}

#[test]
fn rejects_unsupported_collections() {
    reject(
        "print([1] < [2])\n",
        "comparing `list[int]` with `list[int]` using `<`",
    );
    reject("for c in 'ab':\n    print(c)\n", "iterating over a `str`");
    reject("xs = [1]\nxs.sort()\n", "method `sort` of `list[int]`");
    // `or` returns an operand, which only a `bool` can represent here.
    reject(
        "xs = [0, 5]\nx = xs[0] or xs[1]\nprint(x)\n",
        "`or` with a result of type `int`",
    );
    // ty 0.0.24 cannot finish inferring an unannotated list that is updated
    // from its own items, and reports a divergent type.
    reject("xs = [1, 2]\nxs[0] = xs[1]\n", "dynamic-type");
}

#[test]
fn item_reads_survive_stale_narrowing() {
    // ty keeps a narrowed item type after a call or an alias changes the item.
    compare(
        "stale_item_narrowing",
        indoc! {"
            def f(items: list[int]) -> None:
                items[0] = 5

            xs: list[int] = [1, 2]
            xs[0] = True
            f(xs)
            print(xs[0])
            ys = xs
            xs[1] = True
            ys[1] = 7
            print(xs[1], not xs[1])
            if xs[0]:
                print('truthy')
        "},
        "5\n7 False\ntruthy\n",
    );
}

#[test]
fn unreachable_code_is_skipped() {
    compare(
        "unreachable_code",
        indoc! {"
            def first(x: int) -> int:
                if x > 0:
                    return 1
                else:
                    return 2
                after = 'text' + x
                return after

            def second(x: int) -> int:
                if x > 0:
                    return 1
                elif True:
                    return 2
                else:
                    return 3

            def third(x: int) -> int:
                if x > 0:
                    y = 1
                elif True:
                    y = 2
                else:
                    return 0
                return y

            n = 0
            while True:
                n = n + 1
                if n > 2:
                    break
            if False:
                print('dead', n + 'text')
            print(first(3), first(-3), n, second(-1), third(-1))
        "},
        "1 2 3 2 2\n",
    );
}

// A docstring or any other string literal statement emits nothing, and a
// module docstring before `Final` literals keeps them constants.
#[test]
fn docstrings_emit_nothing() {
    compare(
        "docstrings",
        indoc! {r#"
            """Count things.

            >>> count(3)
            3
            """
            from typing import Final

            STEP: Final = 1


            def count(n: int) -> int:
                """Return `n`, one step at a time."""
                total = 0
                for _ in range(n):
                    "a string statement in a loop"
                    total += STEP
                return total


            def nothing() -> None:
                '''Only a docstring.'''


            "a string statement" " implicitly concatenated"
            nothing()
            print(count(3))
        "#},
        "3\n",
    );
    reject(
        indoc! {r#"
            """Doc."""
            print(__doc__)
        "#},
        "reading `__doc__` is not supported",
    );
    reject(
        indoc! {r#"
            def f() -> None:
                """Doc."""
                print(__doc__)
        "#},
        "reading `__doc__` is not supported",
    );
}

#[test]
fn self_containing_list_prints_once() {
    compare(
        "self_containing_list",
        indoc! {"
            items: list[object] = [1]
            items.append(items)
            print(items)
        "},
        "[1, [...]]\n",
    );
}

#[test]
fn nan_matches_only_itself_in_containers() {
    compare(
        "nan_identity",
        indoc! {"
            def folded() -> float:
                return 1e308 * 10 - 1e308 * 10

            big = 1e308 * 10
            x = big - big
            y = big - big
            print([x] == [x], [x] == [y], x == x, (x, 1) == (x, 1))
            print(x in [x], x in [y], x in (y, x), x in {x: 1}, y in {x: 1})
            print({x: 'a'}[x], {x: 1} == {x: 1}, {1: x} == {1: x}, {1: x} == {1: y})
            print([abs(x)] == [x], [+x] == [x], [-(-x)] == [x])
            print([folded()] == [folded()], folded() in [1e308 * 10 - 1e308 * 10])
            items: list[float] = []
            for _ in range(2):
                items.append(1e308 * 10 - 1e308 * 10)
            print(items[0] in [items[1]])
            z = complex(x, 1.0)
            print([z] == [z], [z] == [complex(x, 1.0)])
            inf = 1e308 * 10.0
            u = inf - inf
            w = -u
            print([u] == [u], [u] == [inf - inf], [w] == [w], [-w] == [u])
            c = complex(inf, inf) * 0j
            print([c] == [c], [c] == [c + 0j], c in [c], [-c] == [-c])
        "},
        indoc! {"
            True False False True
            True False True True False
            a True True False
            False True False
            True False
            True
            True False
            True False True False
            True False True False
        "},
    );
}

#[test]
fn self_containing_comparison_raises_recursion_error() {
    compare_error(
        indoc! {"
            a: list[object] = [1]
            a.append(a)
            b: list[object] = [1]
            b.append(b)
            print(a == a, a in [a])
            print(a == b)
        "},
        "RecursionError",
    );
}

// CPython hashes deep keys without a limit, but comparing distinct keys hits
// the recursion limit near depth 1000 on 3.11.
#[test]
fn deeply_nested_tuple_keys() {
    compare(
        "deep_tuple_keys",
        indoc! {"
            def nest(depth: int, k: tuple[object, ...]) -> tuple[object, ...]:
                for _ in range(depth):
                    k = (k,)
                return k


            k = nest(10000, ())
            d = {k: 1}
            print(k in d, d[k], len(d))
            e = {nest(500, ()): 2}
            print(nest(500, ()) in e, e[nest(500, ())], nest(499, ()) in e)
            f = {nest(500, ((1,), 2)): 3}
            print(nest(500, ((1,), 2)) in f, nest(500, ((1, 2),)) in f)
        "},
        "True 1 1\nTrue 2 False\nTrue False\n",
    );
}

#[test]
fn optional_reads_narrow_to_the_checked_type() {
    compare(
        "optional_narrowing",
        indoc! {"
            from typing import Optional


            def find(xs: list[int], target: int) -> int | None:
                for i in range(len(xs)):
                    if xs[i] == target:
                        return i
                return None


            def first(xs: list[str]) -> Optional[str]:
                if len(xs) > 0:
                    return xs[0]


            r = find([4, 5, 6], 5)
            print(r, find([1], 9), first([]), first(['a']))
            if r is not None:
                print(r + 1)
            if r:
                print('truthy', r)
            z = find([0], 0)
            if not z:
                print('falsy', z, z is None, z == 0, z != None)
            d = {'a': 1}
            v = d.get('a')
            print(v, d.get('b'), v == 1, d.get('b') is None)
            items: list[int | None] = [1, None, True]
            for item in items:
                if item is not None:
                    print(item, repr(item))
                else:
                    print('none', repr(item))
            if items[0] is not None:
                print(items[0] + 1)
            n: int | None = None
            while n is None or n < 3:
                if n is None:
                    n = 0
                else:
                    n = n + 1
            print(n)
        "},
        indoc! {"
            1 None None a
            2
            truthy 1
            falsy 0 False True True
            1 None True True
            1 1
            none None
            True True
            2
            3
        "},
    );
}

#[test]
fn unions_test_and_print_their_runtime_value() {
    compare(
        "union_values",
        indoc! {"
            from typing import Union


            def label(x: Union[int, str]) -> str:
                if isinstance(x, int):
                    return 'int ' + repr(x + 1)
                return 'str ' + x


            def pick(flag: bool) -> int | str | None:
                if flag:
                    return 'yes'


            x = 1
            print(x, isinstance(x, (int, float)), isinstance(x, bool))
            x = 'a'
            print(x, isinstance(x, str), isinstance(x, (int, float)))
            print(label(3), label('b'), label(True), pick(True), pick(False))
            y: int | str | None = None
            print(y is None, y == None, repr(y))
            y = 0
            print(y is None, y == 0, not y, repr(y))
            y = '0'
            print(y == '0', repr(y), [y] == ['0'])
            print(isinstance(pick(True), str), isinstance(pick(False), str))
        "},
        indoc! {"
            1 True False
            a True False
            int 4 str b int 2 yes None
            True True None
            False True True 0
            True '0' True
            True False
        "},
    );
}

#[test]
fn calls_fill_in_literal_defaults() {
    compare(
        "literal_defaults",
        indoc! {"
            def greet(name: str | None = None, times: int = 2, loud: bool = False) -> str:
                if name is None:
                    name = 'world'
                if loud or times > 2:
                    return name + '!'
                return name


            def scale(x: float = -1.5, y: complex = 2j) -> complex:
                return x * y


            print(greet(), greet('ann'), greet('bo', 3), greet(None, 1, True))
            print(scale(), scale(2), scale(1, 1j))
        "},
        indoc! {"
            world ann bo! world!
            (-0-3j) 4j 1j
        "},
    );
}

#[test]
fn unions_cross_function_boundaries() {
    compare(
        "union_boundaries",
        indoc! {"
            def f(x: bool | None) -> bool | None:
                return x


            def g() -> int | str:
                while True:
                    return 1


            def h(flag: bool) -> int | str | None:
                if flag:
                    return 1


            d: dict[str, bool] = {'k': True}
            flags: list[bool | None] = [None, False]
            print(f(d.get('k')), f(d.get('z')), f(flags[1]), g(), h(False))
            ys: list[int] | str = [1, 2]
            ys = 'ab'
            print('a' in ys)
        "},
        indoc! {"
            True None False 1 None
            True
        "},
    );
}

#[test]
fn module_globals_are_module_state() {
    compare(
        "module_global",
        indoc! {"
            LIMIT: int | None = None
            ITEMS: list[int] = []


            def limit() -> int:
                if LIMIT is None:
                    return -1
                return LIMIT


            def add(n: int) -> None:
                ITEMS.append(n)


            print(limit())
            LIMIT = 5
            add(limit())
            add(2)
            print(ITEMS)
        "},
        indoc! {"
            -1
            [5, 2]
        "},
    );
    // A function that reads a global before the module assigns it raises.
    compare_error(
        indoc! {"
            def later() -> int:
                return LATER


            print(1)
            print(later())
            LATER = 2
        "},
        "NameError",
    );
    // Reading a global can raise, so it runs in Python's order.
    compare_error(
        indoc! {"
            def unset() -> bool:
                return LATER is None


            def side() -> int:
                print('side')
                return 1


            def show() -> None:
                print(LATER, side())


            print(1)
            print(unset())
            LATER = 2
        "},
        "NameError",
    );
    compare_error(
        indoc! {"
            def side() -> int:
                print('side')
                return 1


            def show() -> None:
                print(LATER, side())


            show()
            LATER = 2
        "},
        "NameError",
    );
}

// The entry imports `left` and `right`, which both import `config`, so
// `config` runs once, first.
const DIAMOND: [(&str, &str); 4] = [
    (
        "input.py",
        indoc! {r#"
            import left
            import right
            from config import describe

            TOTAL = left.value() + right.value()


            def report(extra: int) -> int:
                return TOTAL + extra + right.OFFSET


            if __name__ == "__main__":
                print(report(1))
                print(describe(TOTAL))
        "#},
    ),
    (
        "config.py",
        indoc! {r#"
            print("config starts")
            SCALE = 10
            NAME = "config"


            def describe(n: int) -> int:
                return n * SCALE


            if __name__ == "__main__":
                print("config is not the entry")
            print(__name__)
        "#},
    ),
    (
        "left.py",
        indoc! {r#"
            import config


            def value() -> int:
                return config.SCALE + 1


            print("left", config.NAME)
        "#},
    ),
    (
        "right.py",
        indoc! {"
            from config import SCALE, describe

            OFFSET = describe(2)


            def value() -> int:
                return OFFSET + SCALE
        "},
    ),
];

#[test]
fn final_literals_are_constants() {
    compare_program(
        "final_constant",
        &[
            (
                "input.py",
                indoc! {"
                    from typing import Final

                    import limits
                    from limits import TAG

                    STEP: Final = 3
                    LOW: Final[int] = -9223372036854775808
                    RATE: Final = 2.5
                    HUGE: Final = 1e400
                    ON: Final = True
                    NAME: Final[str] = 'é'
                    WIDE: Final[float] = 1
                    BIG: Final = 99999999999999999999
                    EITHER: Final[int | str] = 5
                    LOOSE: Final[object] = 's'


                    def either() -> bool:
                        return isinstance(EITHER, int) and EITHER == 5


                    def total(n: int) -> int:
                        t = 0
                        for i in range(n):
                            t += STEP
                        return t


                    def scaled() -> float:
                        k: Final = 2
                        return RATE * k


                    LATE: Final = 7
                    print(total(4), LOW, RATE, HUGE, ON, NAME, WIDE, BIG, LATE)
                    print(scaled(), WIDE / 2, NAME + TAG, limits.LIMIT, limits.label())
                    DERIVED: Final = STEP * 2
                    AFTER: Final = 'after'
                    print(DERIVED, AFTER)
                    print(either(), isinstance(EITHER, str), LOOSE, isinstance(limits.CHOICE, str))
                "},
            ),
            (
                "limits.py",
                indoc! {"
                    from typing import Final

                    LIMIT: Final = 10
                    TAG: Final = '!'
                    CHOICE: Final[int | str] = 'c'


                    def label() -> str:
                        return TAG + TAG
                "},
            ),
        ],
        indoc! {"
            12 -9223372036854775808 2.5 inf True é 1 99999999999999999999 7
            5.0 0.5 é! 10 !!
            6 after
            True False s True
        "},
    );
    // A `Final` name bound after code that reads it stays module state.
    compare_error(
        indoc! {"
            from typing import Final


            def later() -> int:
                return LATER


            print(later())
            LATER: Final = 2
        "},
        "NameError",
    );
}

#[test]
fn modules_initialize_once_in_import_order() {
    compare_program(
        "diamond",
        &DIAMOND,
        indoc! {"
            config starts
            config
            left config
            62
            410
        "},
    );
}

#[test]
fn packages_resolve_relative_imports_and_reexports() {
    compare_program(
        "package",
        &[
            (
                "input.py",
                indoc! {"
                    import pkg.core
                    from pkg import twice

                    print(twice(4), pkg.twice(3), pkg.core.twice(5))
                    print(pkg.core.STEP)
                "},
            ),
            (
                "pkg/__init__.py",
                indoc! {r#"
                    from __future__ import annotations

                    from .core import twice

                    print("pkg", __name__)
                "#},
            ),
            (
                "pkg/core.py",
                indoc! {r#"
                    from . import helpers

                    STEP = helpers.add(1, 1)
                    print("core", __name__)


                    def twice(n: int) -> int:
                        return helpers.add(n, n)
                "#},
            ),
            (
                "pkg/helpers.py",
                indoc! {"
                    def add(a: int, b: int) -> int:
                        return a + b
                "},
            ),
        ],
        indoc! {"
            core pkg.core
            pkg pkg
            8 6 10
            2
        "},
    );
}

// A `bool` that reaches an `int` parameter from another module, by an
// alias or through the module, keeps its kind.
#[test]
fn imported_functions_take_bools_as_ints() {
    compare_program(
        "imported_bool_arguments",
        &[
            (
                "input.py",
                indoc! {"
                    import shapes
                    from shapes import show as display
                    from shapes import twice

                    print(display(True), shapes.twice(False), twice(4))
                "},
            ),
            (
                "shapes.py",
                indoc! {r#"
                    def show(x: int) -> str:
                        return f"{x!r} {x + 1}"


                    def twice(n: int) -> str:
                        return f"{n!r} {n * 2}"
                "#},
            ),
        ],
        indoc! {"
            True 2 False 0 4 8
        "},
    );
}

// Run a program that fails on every release and check that the native
// program ends with CPython's error message. CPython's traceback may add a
// suggestion for a misspelled name, which is not part of the message.
fn compare_program_message(files: &Files, message: &str) {
    let suggestion = format!("{message}. Did you mean");
    for version in PYTHONS {
        let (_, python, native) = execute_program(files, version);
        assert_eq!(native.stdout, python.stdout, "{files:?} on {version}");
        for output in [python, native] {
            let error = String::from_utf8(output.stderr).unwrap();
            let last = error.lines().last().unwrap_or_default();
            assert!(!output.status.success(), "{files:?} on {version}");
            assert!(
                last == message || last.starts_with(&suggestion),
                "{version}: {error}"
            );
        }
    }
}

// A module that a function reads must be imported when the read runs. An
// import before any code that can call the module's functions needs no check.
#[test]
fn module_reads_check_that_the_import_ran() {
    const LATE: (&str, &str) = (
        "late.py",
        indoc! {"
            VALUE = 1


            def double(n: int) -> int:
                return n * 2
        "},
    );
    compare_program(
        "late_import",
        &[
            (
                "input.py",
                indoc! {"
                    import early


                    def total() -> int:
                        return early.BASE + late.VALUE + late.double(2) + double(1)


                    print(early.BASE)
                    import late
                    from late import double

                    print(total())
                "},
            ),
            ("early.py", "BASE = 100\n"),
            LATE,
        ],
        "100\n107\n",
    );
    for (entry, name) in [
        ("def f() -> int:\n    return late.VALUE\n", "late"),
        ("def f() -> int:\n    return late.double(1)\n", "late"),
        ("def f() -> int:\n    return double(1)\n", "double"),
    ] {
        let entry = format!("{entry}\n\nprint(f())\nimport late\nfrom late import double\n");
        compare_program_message(
            &[("input.py", &entry), LATE],
            &format!("NameError: name '{name}' is not defined"),
        );
    }
    // A module that another module imports checks its own imports too.
    compare_program_message(
        &[
            ("input.py", "import reader\n"),
            (
                "reader.py",
                indoc! {"
                    def f() -> int:
                        return late.VALUE


                    print(f())
                    import late
                "},
            ),
            LATE,
        ],
        "NameError: name 'late' is not defined",
    );
}

const HELPER: (&str, &str) = (
    "helper.py",
    indoc! {r#"
        print("helper runs")
        VALUE = 10


        def double(n: int) -> int:
            return n * 2
    "#},
);

// An import in a block or function runs the module's code on the first
// import that executes, and binds its names in the scope that runs it.
#[test]
fn imports_inside_blocks_and_functions() {
    compare_program(
        "block_imports",
        &[
            (
                "input.py",
                indoc! {r#"
                    def local(n: int) -> int:
                        import helper
                        from helper import VALUE, double
                        return helper.double(n) + double(VALUE)


                    def later() -> int:
                        return helper.VALUE


                    def maybe(flag: bool) -> int:
                        if flag:
                            from helper import double as twice
                            return twice(1)
                        return 0


                    def tool() -> int:
                        from pkg.tools import triple
                        return triple(2)


                    print("start", maybe(False))
                    for i in range(3):
                        import helper
                        print(i, helper.VALUE)
                    print(local(1), later(), maybe(True))

                    if __name__ == "__main__":
                        import pkg.tools
                        print(pkg.tools.triple(1), tool())
                "#},
            ),
            HELPER,
            ("pkg/__init__.py", "print('pkg runs')\n"),
            (
                "pkg/tools.py",
                indoc! {"
                    def triple(n: int) -> int:
                        import helper
                        return n * 3 + helper.VALUE - 10
                "},
            ),
        ],
        indoc! {"
            start 0
            helper runs
            0 10
            1 10
            2 10
            22 10 2
            pkg runs
            3 6
        "},
    );
    // A function reads a module that only a branch the program skips imports.
    compare_program_message(
        &[
            (
                "input.py",
                indoc! {"
                    def flag() -> bool:
                        return False


                    def read() -> int:
                        return helper.VALUE


                    if flag():
                        import helper
                    print(read())
                "},
            ),
            HELPER,
        ],
        "NameError: name 'helper' is not defined",
    );
}

#[test]
fn rejects_unbound_reads_and_unsupported_block_imports() {
    // A module-level read needs an import on every path before it, and so
    // does a read in the function that imports.
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                def flag() -> bool:
                    return False


                def f() -> int:
                    if flag():
                        import helper
                    return helper.VALUE


                def g() -> int:
                    if flag():
                        from helper import double
                    return double(1)


                if flag():
                    import helper
                print(helper.VALUE)
            "},
        ),
        HELPER,
    ]);
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:8:12: error[possibly-unbound] reading `helper` before every path assigns it is not supported",
            "input.py:14:12: error[possibly-unbound] reading `double` before every path assigns it is not supported",
            "input.py:19:7: error[possibly-unbound] reading `helper` before every path assigns it is not supported",
        ],
        "{errors}"
    );
    // A call needs one function, whichever import ran.
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                def flag() -> bool:
                    return False


                if flag():
                    from helper import double as g
                else:
                    from other import g
                print(g(1))
            "},
        ),
        HELPER,
        ("other.py", "def g(n: int) -> int:\n    return n\n"),
    ]);
    assert_eq!(
        errors.trim_end(),
        "input.py:9:7: error[unsupported-operation] calling `g`, which imports bind to different functions is not supported",
    );
    // The gate rejects a module the program cannot include, but accepts an
    // import cycle that an import in a function closes.
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {r#"
                import a

                print(a.f())
                if __name__ == "__main__":
                    import doctest
                    doctest.testmod()
            "#},
        ),
        (
            "a.py",
            indoc! {"
                def f() -> int:
                    import b
                    return b.X
            "},
        ),
        ("b.py", "import a\n\nX = 1\n"),
    ]);
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:5:12: error[unsupported-syntax] importing `doctest` from outside the source root is not supported yet",
        ],
        "{errors}"
    );
}

// A module binds a name in a block only on some paths, and a package has a
// submodule attribute only once some import of the submodule finishes.
#[test]
fn rejects_reads_of_names_a_module_may_not_bind() {
    const BLOCK: (&str, &str) = (
        "block.py",
        indoc! {"
            def flag() -> bool:
                return False


            if flag():
                from helper import double
        "},
    );
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                import block
                import pkg
                from block import double


                def load() -> None:
                    import pkg.sub


                print(block.double(1), pkg.sub.X)
            "},
        ),
        BLOCK,
        HELPER,
        ("pkg/__init__.py", ""),
        ("pkg/sub.py", "X = 1\n"),
    ]);
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:3:19: error[unsupported-operation] importing `double`, which `block` binds in a block is not supported",
            "input.py:10:7: error[unsupported-operation] calling `double`, which `block` binds in a block is not supported",
        ],
        "{errors}"
    );
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                import pkg


                def load() -> None:
                    import pkg.sub


                print(pkg.sub.X)
            "},
        ),
        ("pkg/__init__.py", ""),
        ("pkg/sub.py", "X = 1\n"),
    ]);
    assert_eq!(
        errors.trim_end(),
        "input.py:8:7: error[possibly-unbound] reading submodule `pkg.sub` before every path imports it is not supported",
    );
    // A call of a name that a rejected statement imports is not reported again.
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                def flag() -> bool:
                    return False


                if flag():
                    x = 1
                if x > 0:
                    import helper
                    from helper import double
                print(double(1), helper.VALUE)
            "},
        ),
        HELPER,
    ]);
    assert_eq!(
        errors.trim_end(),
        "input.py:7:4: error[possibly-unbound] reading `x` before every path assigns it is not supported",
    );
}

// What a module path or an imported name refers to can depend on which
// imports ran.
#[test]
fn rejects_names_whose_target_depends_on_the_path() {
    // A module that rebinds a function in a block may call either one.
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                import rebind
                from rebind import double as twice

                print(rebind.double(1), twice(1))
            "},
        ),
        (
            "rebind.py",
            indoc! {"
                from helper import double


                def flag() -> bool:
                    return False


                if flag():
                    from other import double
            "},
        ),
        HELPER,
        ("other.py", "def double(n: int) -> int:\n    return n\n"),
    ]);
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:2:20: error[unsupported-type] `double` has type (def double(n: int) -> int) | (def double(n: int) -> int)",
            "input.py:4:7: error[unsupported-operation] calling `double`, which `rebind` binds in a block is not supported",
        ],
        "{errors}"
    );
    // An import of `pkg.core` sets the attribute on the package, not on the
    // module that an aliased import binds to `pkg`. A module that another
    // imports in a block is not its submodule.
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                import util as pkg
                import pkg.core as c
                import lazy


                def read() -> int:
                    return pkg.core.X


                def load() -> None:
                    import util.core


                print(read(), c.X, lazy.helper.VALUE)
            "},
        ),
        (
            "lazy.py",
            indoc! {"
                def flag() -> bool:
                    return False


                if flag():
                    import helper
            "},
        ),
        HELPER,
        ("util/__init__.py", ""),
        ("util/core.py", "X = 2\n"),
        ("pkg/__init__.py", ""),
        ("pkg/core.py", "X = 1\n"),
    ]);
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:7:12: error[possibly-unbound] reading submodule `pkg.core` before every path imports it is not supported",
            "input.py:14:20: error[possibly-unbound] reading `lazy.helper` before every path of `lazy` binds it is not supported",
        ],
        "{errors}"
    );
    // A function imported from outside the source root has no path to call.
    let errors = reject_program(&[(
        "input.py",
        "from typing import is_typeddict\n\nprint(is_typeddict(1))\n",
    )]);
    assert_eq!(
        errors.trim_end(),
        "input.py:3:7: error[unsupported-operation] calling `is_typeddict`, which this module does not define is not supported",
    );
}

// `TYPE_CHECKING` is `False` at runtime, so a module that only imports
// under it never runs, and an unused import of it changes nothing.
#[test]
fn imports_under_type_checking_like_cpython() {
    compare_program(
        "type_checking",
        &[
            (
                "input.py",
                indoc! {"
                    from typing import TYPE_CHECKING

                    import quiet

                    if TYPE_CHECKING:
                        from typing import Any

                        from loud import VALUE


                    def checking() -> int:
                        if TYPE_CHECKING:
                            import loud
                        return 1


                    print(checking(), quiet.ANSWER)
                "},
            ),
            (
                "quiet.py",
                "from typing import TYPE_CHECKING\n\nANSWER = 42\n",
            ),
            ("loud.py", "print(\"loud ran\")\nVALUE = 1\n"),
        ],
        "1 42\n",
    );
}

// ty types `TYPE_CHECKING` as `True` wherever its value flows and drops the
// code that runs when it is `False`, so only the test of an `if` that only
// imports names bound nowhere else may read it.
#[test]
fn rejects_reading_type_checking() {
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                from typing import TYPE_CHECKING
                from typing import TYPE_CHECKING as CHECKING

                x = 1
                if not TYPE_CHECKING:
                    x = 2
                if TYPE_CHECKING:
                    import helper
                else:
                    x = 3
                y = TYPE_CHECKING
                if TYPE_CHECKING:
                    from helper import x


                def checking() -> bool:
                    return TYPE_CHECKING


                print(x, y, checking())
            "},
        ),
        ("helper.py", "x = 1\n"),
    ]);
    let reading = "error[unsupported-syntax] reading `TYPE_CHECKING` other than in the test of an `if` that only imports is not supported";
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:2:20: error[unsupported-syntax] importing `TYPE_CHECKING` under another name is not supported".to_owned(),
            format!("input.py:5:8: {reading}"),
            format!("input.py:7:4: {reading}"),
            format!("input.py:11:5: {reading}"),
            "input.py:12:4: error[unsupported-syntax] an `if TYPE_CHECKING:` that imports a name bound elsewhere is not supported".to_owned(),
            format!("input.py:17:12: {reading}"),
        ],
        "{errors}"
    );
    // ty takes any name `TYPE_CHECKING` as `True`, whatever binds it.
    let errors = reject_program(&[(
        "input.py",
        "TYPE_CHECKING = False\nx = 1\nwhile TYPE_CHECKING:\n    x = 2\nprint(x)\n",
    )]);
    assert_eq!(errors.trim_end(), format!("input.py:3:7: {reading}"));
    // A builtin or a second block binds the name when the block does not
    // run.
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                from typing import TYPE_CHECKING

                if TYPE_CHECKING:
                    from helper import abs
                if TYPE_CHECKING:
                    from helper import x
                if TYPE_CHECKING:
                    from helper import x


                def f() -> int:
                    return abs(-3)


                print(f())
            "},
        ),
        (
            "helper.py",
            "x = 1\n\n\ndef abs(n: int) -> int:\n    return n\n",
        ),
    ]);
    let rebinds = "error[unsupported-syntax] an `if TYPE_CHECKING:` that imports a name bound elsewhere is not supported";
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [3, 5, 7].map(|line| format!("input.py:{line}:4: {rebinds}")),
        "{errors}"
    );
}

#[test]
fn rejects_cycles_and_imports_across_files_in_one_report() {
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                import json
                import a
                import helper
            "},
        ),
        ("a.py", "import b\n\nX = 1\n"),
        // The second import of `a` closes the same cycle.
        (
            "b.py",
            indoc! {"
                from a import X
                import a

                print(X, a.X)
            "},
        ),
        (
            "helper.py",
            indoc! {"
                import os
                import input


                def f() -> int:
                    import a
                    return 1
            "},
        ),
    ]);
    let lines = errors.lines().collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            "b.py:1:15: error[import-cycle] import cycle (`a` -> `b` -> `a`) is not supported",
            "helper.py:1:8: error[unsupported-syntax] importing `os` from outside the source root is not supported yet",
            "helper.py:2:8: error[unsupported-syntax] importing the entry module is not supported",
            "input.py:1:8: error[unsupported-syntax] importing `json` from outside the source root is not supported yet",
        ],
        "{errors}"
    );
}

// ty reports an import that rebinds a function as an invalid assignment, but
// accepts a function that rebinds an imported name.
#[test]
fn rejects_functions_that_share_a_name_with_an_import() {
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                from util import double
                import util as tools


                def double(n: int) -> int:
                    return n + n


                def tools() -> int:
                    return 0


                print(double(2))
            "},
        ),
        (
            "util.py",
            indoc! {"
                def double(n: int) -> int:
                    return n * 2
            "},
        ),
    ]);
    let lines = errors.lines().collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            "input.py:5:5: error[unsupported-syntax] function `double` with the name of an import is not supported",
            "input.py:9:5: error[unsupported-syntax] function `tools` with the name of an import is not supported",
        ],
        "{errors}"
    );
}

// ty types a module's importers against its stub, so a stub in the source
// root is rejected wherever an import reaches it.
#[test]
fn rejects_first_party_stubs() {
    let errors = reject_program(&[
        (
            "input.py",
            indoc! {"
                import util
                from pkg import core
                import typed.mod

                print(util.double(2), core.STEP, typed.mod.STEP)
            "},
        ),
        (
            "util.py",
            indoc! {"
                def double(n: int) -> int:
                    return n * 2
            "},
        ),
        ("util.pyi", "def double(n: int) -> int: ...\n"),
        ("pkg/__init__.py", ""),
        ("pkg/core.py", "STEP = 1\n"),
        ("pkg/core.pyi", "STEP: int\n"),
        // A package's stub is reached through its submodule.
        ("typed/__init__.py", ""),
        ("typed/__init__.pyi", ""),
        // The package's stub hides its submodules, so ferropy does not load them.
        ("typed/mod.py", "from . import missing\n\nSTEP = 2\n"),
    ]);
    let lines = errors.lines().collect::<Vec<_>>();
    assert_eq!(
        lines,
        [
            "input.py:1:8: error[unsupported-syntax] importing `util` from a stub file is not supported",
            "input.py:2:17: error[unsupported-syntax] importing `pkg.core` from a stub file is not supported",
            "input.py:3:8: error[unsupported-syntax] importing `typed` from a stub file is not supported",
        ],
        "{errors}"
    );
}

// `build` names the binary after the input in the working directory, and
// `run` exits with the program's status.
#[test]
fn build_and_run_commands() {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    let ferropy = |command: &str, source: &str| {
        fs::write(dir.join("app.py"), source).unwrap();
        let mut ferropy = ferropy(&dir, command);
        ferropy.args(["app.py", "--", "extra"]).output().unwrap()
    };

    let output = ferropy("run", "print(1 // 0)\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("ZeroDivisionError:"), "{error}");
    let binary = dir.join(binary("app"));
    assert!(!binary.exists());

    // Only `run` takes program arguments.
    let output = ferropy("build", "print(6 * 7)\n");
    assert!(
        !output.status.success() && String::from_utf8(output.stderr).unwrap().contains("Usage:"),
    );
    let mut build = support::ferropy(&dir);
    build.arg("app.py");
    if !optimized() {
        build.arg("--debug");
    }
    let output = build.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let output = Command::new(binary).output().unwrap();
    assert_eq!(
        output.stdout,
        text_mode(
            "42
"
        )
        .as_bytes()
    );

    // Like cp, an existing directory receives the binary under its name.
    fs::create_dir(dir.join("bin")).unwrap();
    let output = build.args(["-o", "bin"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let output = Command::new(dir.join("bin").join(self::binary("app")))
        .output()
        .unwrap();
    assert_eq!(
        output.stdout,
        text_mode(
            "42
"
        )
        .as_bytes()
    );
}

// `-o` into a missing directory fails before writing anything there.
#[test]
fn build_rejects_a_missing_output_directory() {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    fs::write(dir.join("app.py"), "print(42)\n").unwrap();
    let output = ferropy(&dir, "build")
        .args(["-o", "missing/app", "app.py"])
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        !output.status.success() && error.contains("the directory missing does not exist"),
        "{error}"
    );
    assert!(!dir.join("missing").exists());
}

// A package directory runs as its `__main__.py`, which imports the modules
// beside it as `python app/` does, and its binary is named after the
// directory.
#[test]
fn package_directory_builds_its_main_module() {
    const MAIN: &str = "import helper\n\nprint(helper.double(21), __name__)\n";
    let dir = support::test_dir();
    fs::create_dir_all(dir.join("app")).unwrap();
    fs::create_dir(dir.join("bin")).unwrap();
    fs::write(dir.join("app/__main__.py"), MAIN).unwrap();
    fs::write(
        dir.join("app/helper.py"),
        "def double(n: int) -> int:\n    return n * 2\n",
    )
    .unwrap();
    support::lock(&dir.join("app"), "app");

    // The default output `./app` is the package itself, except on Windows,
    // where the binary is `app.exe`.
    let output = ferropy(&dir, "build").arg("app").output().unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    if cfg!(windows) {
        assert!(output.status.success(), "{error}");
    } else {
        assert!(
            !output.status.success() && error.contains("would replace the input"),
            "{error}"
        );
    }

    let binary = dir.join("bin").join(binary("app"));
    for version in PYTHONS {
        let output = ferropy(&dir.join("bin"), "build")
            .args(["--python-version", version, "../app/"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let python = cpython(version, &dir.join("app"));
        let native = Command::new(&binary).output().unwrap();
        assert!(python.status.success() && native.status.success());
        assert_eq!(
            native.stdout,
            text_mode("42 __main__\n").as_bytes(),
            "{version}"
        );
        assert_eq!(native.stdout, python.stdout, "{version}");
    }
    assert!(dir.join("app/.ferropy/app/src/main.rs").exists());

    // The entry is the input too.
    let output = ferropy(&dir, "build")
        .args(["app", "-o", "app/__main__.py"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        fs::read(dir.join("app/__main__.py")).unwrap(),
        MAIN.as_bytes()
    );
}
