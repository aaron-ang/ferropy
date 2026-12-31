//! Library output, compared with importing the module in Python.

use std::{fs, path::Path, process::Command};

use indoc::indoc;

use super::{differential, native};
use crate::support::{self, Program, RELEASES, SNAPSHOT_RELEASE};

support::per_release!(rejects_type_only_marker);

fn rejects_type_only_marker(python: &str) {
    let source = indoc! {"
        from typing import TYPE_CHECKING
        if TYPE_CHECKING:
            from ferropy import native
        @native
        def chosen() -> int:
            return 1
    "};
    let dir = support::test_dir();
    fs::write(dir.join("input.py"), source).unwrap();
    let cpython = support::cpython(python)
        .current_dir(&dir)
        .arg("input.py")
        .output()
        .unwrap();
    assert!(!cpython.status.success());
    // Tracebacks contain the temporary program path.
    assert!(
        String::from_utf8_lossy(&cpython.stderr)
            .contains("NameError: name 'native' is not defined")
    );
    let report = support::rejection(
        source,
        &[
            "--lib",
            "--python-version",
            python,
            "--output-format",
            "concise",
        ],
    );
    insta::allow_duplicates! {
        insta::assert_snapshot!(support::errors(&report), @"input.py:5:5: error[unsupported-syntax] decorator on a function that a library build exports is not supported");
    }
}

// Copy the library module `libt` and the module `state` that it imports into
// `dir`. The module's code raises on its first import, so the next import
// runs it again, and `state`, which imported cleanly, keeps its list.
fn write_library(dir: &Path) {
    for file in ["libt.py", "state.py"] {
        fs::copy(support::fixture(&format!("library/{file}")), dir.join(file)).unwrap();
    }
}

fn emit_library(dir: &Path, python: &str) -> String {
    write_library(dir);
    support::stdout(differential::ferropy(dir, "check").args([
        "--lib",
        "--output-format",
        "concise",
        "--python-version",
        python,
        "libt.py",
    ]));
    fs::read_to_string(dir.join(".ferropy/libt.lib/src/lib.rs")).unwrap()
}

fn call_library(dir: &Path, rust: &str) -> String {
    call_library_from(dir, rust, &support::fixture("library/caller.rs"))
}

fn call_library_from(dir: &Path, rust: &str, caller: &Path) -> String {
    let library = dir.join("lib.rs");
    let rlib = dir.join("liblibt.rlib");
    fs::write(&library, rust).unwrap();
    support::stdout(
        Command::new("rustc")
            .args(native::runtime_args())
            .args(["--crate-type=rlib", "--crate-name=libt"])
            .arg(&library)
            .arg("-o")
            .arg(&rlib),
    );
    let program = dir.join(support::exe("caller"));
    support::stdout(
        Command::new("rustc")
            .args(native::runtime_args())
            .arg(format!("--extern=libt={}", rlib.display()))
            .arg(caller)
            .arg("-o")
            .arg(&program),
    );
    support::stdout(&mut Command::new(program))
}

// The module's code runs once under its own name, and again after it raised.
// Keywords become raw identifiers, clashing parameters gain `_`, and `_` names
// stay private. An `int` parameter takes any number, as in Python.
#[test]
fn library() {
    let mut snapshot = None;
    for version in RELEASES {
        let dir = support::test_dir();
        let rust = emit_library(&dir, version);
        fs::copy(support::fixture("library/caller.py"), dir.join("caller.py")).unwrap();
        let python = differential::cpython(version, &dir.join("caller.py"));
        assert!(python.status.success(), "{python:?}");
        let python = String::from_utf8(python.stdout).unwrap();
        assert_eq!(call_library(&dir, &rust), python, "{version}");
        if version == SNAPSHOT_RELEASE {
            snapshot = Some(differential::snapshot_rust(&rust, &dir));
        }
    }
    insta::assert_snapshot!(snapshot.unwrap());
}

// Write `source` to `file` in `dir` and return the rejection report that
// checking `input` as a library prints.
fn rejected_library(dir: &Path, file: &str, source: &str, input: &str) -> String {
    let path = dir.join(file);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, source).unwrap();
    let output = differential::ferropy(dir, "check")
        .args(["--lib", "--output-format", "concise", input])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8(output.stderr).unwrap()
}

#[test]
fn library_functions_do_not_exchange_objects() {
    let source = indoc! {"
        from collections.abc import Callable, Iterable


        class Node:
            pass


        def one() -> Node | None:
            return None


        def either() -> Node | int:
            return 1


        def nested(nodes: dict[str, tuple[int, list[Node]]]) -> int:
            return len(nodes)


        def iterate(nodes: Iterable[Node]) -> None:
            pass


        def call(function: Callable[[list[Node]], int]) -> int:
            return function([])


        def plain(values: list[int]) -> int | str:
            return len(values)
    "};
    let error = rejected_library(&support::test_dir(), "nodes.py", source, "nodes.py");
    insta::assert_snapshot!(error, @"
    nodes.py:8:14: error[unsupported-type] an object in the signature of a library function is not supported yet
    nodes.py:12:17: error[unsupported-type] an object in the signature of a library function is not supported yet
    nodes.py:16:19: error[unsupported-type] an object in the signature of a library function is not supported yet
    nodes.py:20:20: error[unsupported-type] an object in the signature of a library function is not supported yet
    nodes.py:24:30: error[unsupported-type] an object in the signature of a library function is not supported yet
    nodes.py:8:5: info[fallback] `one` needs the interpreter: it has an error
    nodes.py:12:5: info[fallback] `either` needs the interpreter: it has an error
    nodes.py:16:5: info[fallback] `nested` needs the interpreter: it has an error
    nodes.py:20:5: info[fallback] `iterate` needs the interpreter: it has an error
    nodes.py:24:5: info[fallback] `call` needs the interpreter: it has an error
    ");
}

#[test]
fn library_rejections() {
    let dir = support::test_dir();
    let check = |file: &str, source: &str, input: &str| rejected_library(&dir, file, source, input);

    let error = check("named.py", "def self() -> int:\n    return 1\n", "named.py");
    insta::assert_snapshot!(error, @"
    named.py:1:5: error[unsupported-syntax] a library function named `self` is not supported
    named.py:1:5: info[fallback] `self` needs the interpreter: it has an error
    ");
    assert!(!dir.join(".ferropy").exists());

    let error = check(
        "private.py",
        indoc! {"
            __all__ = [\"_\"]
            def _() -> int:
                return 1
        "},
        "private.py",
    );
    insta::assert_snapshot!(error, @"
    private.py:2:5: error[unsupported-syntax] a library function named `_` is not supported
    private.py:2:5: info[fallback] `_` needs the interpreter: it has an error
    ");
    let error = check(
        "decorated.py",
        indoc! {"
            from ferropy import native
            @native
            @native
            def value() -> int:
                return 1
        "},
        "decorated.py",
    );
    insta::assert_snapshot!(error, @"
    decorated.py:2:1: error[native-marker] native marker with another decorator is not supported
    decorated.py:4:5: error[unsupported-syntax] decorator on a function that a library build exports is not supported
    decorated.py:4:5: info[fallback] `value` needs the interpreter: it has an error
    ");

    let error = check(
        "tasks.py",
        indoc! {"
            async def _private() -> int:
                return 1
            async def exported() -> int:
                return await _private()
        "},
        "tasks.py",
    );
    insta::assert_snapshot!(error, @"
    tasks.py:3:11: error[unsupported-syntax] `async` function that a library build exports is not supported yet
    tasks.py:3:11: info[fallback] `exported` needs the interpreter: it has an error
    ");

    let error = check(
        "mutation.py",
        indoc! {"
            import ferropy
            ferropy.native = ferropy.native
            @ferropy.native
            def value() -> int:
                return 1
        "},
        "mutation.py",
    );
    insta::assert_snapshot!(error, @"
    mutation.py:2:1: error[unsupported-syntax] assigning to another module's attribute is not supported
    mutation.py:2:1: info[fallback] the top level of `mutation` needs the interpreter: it has an error
    mutation.py:4:5: info[fallback] `value` needs the interpreter: it reads `ferropy`, which code in the interpreter binds
    ");

    let error = check(
        "computed.py",
        "__all__ = [\"value\"]\n__all__ += [\"other\"]\ndef value() -> int:\n    return 1\n",
        "computed.py",
    );
    insta::assert_snapshot!(error, @"
    computed.py:1:1: error[unsupported-syntax] an `__all__` other than one literal list or tuple of strings that the module uses nowhere else is not supported
    computed.py:1:1: info[fallback] the top level of `computed` needs the interpreter: it has an error
    ");

    // Python cannot import a module whose file name is not an identifier.
    let error = check("my-lib.py", "print(1)\n", "my-lib.py");
    insta::assert_snapshot!(error, @"Error: a library is named after its module, and `my-lib` is not a module name");
    let error = check("pkg/__main__.py", "print(1)\n", "pkg");
    insta::assert_snapshot!(error, @"Error: a library is one module: pass a Python file instead of the directory pkg");
    let error = check("pkg/__init__.py", "print(1)\n", "pkg/__init__.py");
    insta::assert_snapshot!(error, @"Error: a library is named after its module, and `__init__` is not a module name");

    // A failed import leaves the partial module alive for its cycle, so the
    // library cannot reset it.
    fs::write(dir.join("x.py"), "import y\n").unwrap();
    fs::write(
        dir.join("y.py"),
        "def f() -> int:\n    import x\n    return 1\n",
    )
    .unwrap();
    let error = check("cyclic.py", "import x\n", "cyclic.py");
    insta::assert_snapshot!(error, @"
    x.py:1:1: error[import-cycle] an import cycle in a library is not supported
    y.py:2:5: error[import-cycle] an import cycle in a library is not supported
    x.py:1:1: info[fallback] the top level of `x` needs the interpreter: it has an error
    y.py:1:5: info[fallback] `f` needs the interpreter: it has an error
    ");
}

#[test]
fn rejects_library_functions_in_blocks() {
    let dir = support::test_dir();
    let check = |file: &str, source: &str| rejected_library(&dir, file, source, file);

    let error = check(
        "blocks.py",
        indoc! {"
            def pick() -> bool:
                return True


            if pick():
                def area() -> int:
                    return 1
                def _helper() -> int:
                    return 2
        "},
    );
    insta::assert_snapshot!(error, @"
    blocks.py:6:9: error[unsupported-syntax] a library function `area` defined in a block is not supported
    blocks.py:6:9: info[fallback] the top level of `blocks` needs the interpreter: it has an error
    ");

    let error = check(
        "marked.py",
        indoc! {"
            from ferropy import native


            def pick() -> bool:
                return True


            if pick():
                @native
                def area() -> int:
                    return 1
        "},
    );
    insta::assert_snapshot!(error, @"
    marked.py:9:5: error[native-marker] native marker on a function other than a top-level function or a method of a top-level class is not supported
    marked.py:9:5: info[fallback] the top level of `marked` needs the interpreter: it has an error
    ");
}

// A Rust project depends on the printed directory by path. A library has no
// binary, so `-o` does not apply.
#[test]
fn build_library_command() {
    let dir = support::test_dir();
    support::lock(&dir, "libt.lib");
    write_library(&dir);
    let output = support::stdout(differential::ferropy(&dir, "build").args(["--lib", "libt.py"]));
    assert_eq!(
        Path::new(output.trim()),
        Path::new(".ferropy").join("libt.lib")
    );
    let manifest = fs::read_to_string(dir.join(".ferropy/libt.lib/Cargo.toml")).unwrap();
    assert!(manifest.contains("name = \"libt\""), "{manifest}");
    support::stdout(
        Command::new("cargo")
            .current_dir(dir.join(".ferropy/libt.lib"))
            .args(["test", "--offline", "--locked", "--doc"])
            .env("CARGO_TARGET_DIR", support::target()),
    );

    let output = support::ferropy(&dir)
        .args(["build", "--lib", "-o", "out", "libt.py"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8(output.stderr)
            .unwrap()
            .contains("cannot be used with")
    );
}

// The root of the crate describes the classes of the entry module.
#[test]
fn library_functions_use_objects() {
    let dir = support::test_dir();
    support::lock(&dir, "objects.lib");
    fs::write(
        dir.join("objects.py"),
        indoc! {"
            class Pair:
                def __init__(self, first: str) -> None:
                    self.first = first

                def keys(self) -> list[str]:
                    return [self.first]

                def __getitem__(self, key: str) -> int:
                    return len(key)


            def size(first: str) -> int:
                make = Pair
                values: dict[str, int] = {}
                values.update(make(first))
                return values[first]
        "},
    )
    .unwrap();
    support::stdout(differential::ferropy(&dir, "build").args(["--lib", "objects.py"]));
}

#[test]
fn dunder_all_exports() {
    let dir = support::test_dir();
    fs::write(
        dir.join("listed.py"),
        indoc! {"
            __all__ = [\"visible\", \"_chosen\"]
            def visible() -> int:
                return 1
            def _chosen() -> int:
                return 2
            def hidden() -> int:
                return 3
        "},
    )
    .unwrap();
    support::stdout(differential::ferropy(&dir, "check").args(["--lib", "listed.py"]));
    let rust = fs::read_to_string(dir.join(".ferropy/listed.lib/src/lib.rs")).unwrap();
    let exported: Vec<&str> = rust
        .lines()
        .filter_map(|line| line.strip_prefix("pub fn "))
        .filter_map(|rest| rest.split('(').next())
        .collect();
    assert_eq!(exported, ["visible", "_chosen", "__import__"]);
}

#[test]
fn explicit_exports() {
    let dir = support::test_dir();
    Program::fixture("library_exports", "libt.py").write(&dir);
    let caller = support::fixture("library_exports/caller.rs");
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    let mut snapshot = None;
    for version in RELEASES {
        support::stdout(differential::ferropy(&dir, "check").args([
            "--lib",
            "--python-version",
            version,
            "libt.py",
        ]));
        let rust = fs::read_to_string(dir.join(".ferropy/libt.lib/src/lib.rs")).unwrap();
        let output = call_library_from(&dir, &rust, &caller);
        let expected = support::stdout(
            support::cpython(version)
                .current_dir(&dir)
                .env("PYTHONPATH", &package)
                .args([
                    "-c",
                    "from libt import greet, _chosen, _aliased; print(greet('Ada')); print(_chosen()); print(_aliased())",
                ]),
        );
        assert_eq!(support::text_mode(&output), expected, "{version}");
        let hidden = dir.join("hidden.rs");
        fs::write(&hidden, "fn main() { libt::prefix(); }\n").unwrap();
        let output = Command::new("rustc")
            .args(native::runtime_args())
            .arg(format!(
                "--extern=libt={}",
                dir.join("liblibt.rlib").display()
            ))
            .arg(&hidden)
            .arg("-o")
            .arg(dir.join(support::exe("hidden")))
            .output()
            .unwrap();
        assert!(!output.status.success(), "internal helper was exported");
        if version == SNAPSHOT_RELEASE {
            snapshot = Some(differential::snapshot_rust(&rust, &dir));
        }
    }
    insta::assert_snapshot!(snapshot.unwrap());
}

support::per_release!(identity_decorator);

fn identity_decorator(python: &str) {
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    let source = indoc! {"
        import inspect
        import ferropy
        from ferropy import native as mark

        def original(value: int, /, step: int = 1, *, scale: float = 2.0) -> float:
            return (value + step) * scale

        before = inspect.signature(original)
        annotations = original.__annotations__
        assert ferropy.native(original) is original
        assert mark(original) is original
        assert inspect.signature(original) == before
        assert original.__annotations__ is annotations
        assert original(4, scale=3.0) == 15.0
        print('ok')
    "};
    let output = support::stdout(
        support::cpython(python)
            .env("PYTHONPATH", package)
            .args(["-c", source]),
    );
    assert_eq!(output, support::text_mode("ok\n"));
}

#[test]
fn borrowed_handles_in_wide_wrappers() {
    let mut snapshot = None;
    for version in RELEASES {
        let dir = support::test_dir();
        Program::fixture("ownership_library", "libt.py").write(&dir);
        support::stdout(differential::ferropy(&dir, "check").args([
            "--lib",
            "--python-version",
            version,
            "libt.py",
        ]));
        let rust = fs::read_to_string(dir.join(".ferropy/libt.lib/src/lib.rs")).unwrap();
        let python = differential::cpython(version, &dir.join("caller.py"));
        assert!(python.status.success(), "{python:?}");
        assert_eq!(
            call_library_from(
                &dir,
                &rust,
                &support::fixture("ownership_library/caller.rs")
            ),
            String::from_utf8(python.stdout).unwrap(),
            "{version}",
        );
        if version == SNAPSHOT_RELEASE {
            snapshot = Some(rust);
        }
    }
    insta::assert_snapshot!(snapshot.unwrap());
}

// A wide copy keeps the variables that nested functions share in cells of
// wide types, which the wide copies of those functions take.
#[test]
fn cells_in_wide_wrappers() {
    compare_library("cell_library");
}

// The modules a library imports read what its entry module defines.
#[test]
fn inheritance_across_library_modules() {
    compare_library("inheritance_library");
}

// An error that leaves a library function moves to other threads, and names
// the class of the exception and the built-in class it derives from.
#[test]
fn library_errors_leave_their_thread() {
    compare_library("exception_library");
}

// The implementation of an overloaded function is the function a library
// exports.
#[test]
fn overloads_in_a_library() {
    compare_library("overload_library");
}

fn compare_library(fixture: &str) {
    for version in RELEASES {
        let dir = support::test_dir();
        Program::fixture(fixture, "libt.py").write(&dir);
        support::stdout(differential::ferropy(&dir, "check").args([
            "--lib",
            "--python-version",
            version,
            "libt.py",
        ]));
        let rust = fs::read_to_string(dir.join(".ferropy/libt.lib/src/lib.rs")).unwrap();
        let python = differential::cpython(version, &dir.join("caller.py"));
        assert!(python.status.success(), "{python:?}");
        assert_eq!(
            call_library_from(
                &dir,
                &rust,
                &support::fixture(&format!("{fixture}/caller.rs"))
            ),
            String::from_utf8(python.stdout).unwrap(),
            "{version}",
        );
    }
}
