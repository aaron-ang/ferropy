//! Library output, compared with importing the module in Python.

use std::{fs, path::Path, process::Command};

use indoc::indoc;

use super::{differential::cpython, native::runtime_args};
use crate::support;
use crate::support::{RELEASES, SNAPSHOT_RELEASE};

// The module's code raises on its first import, so the next import runs it
// again, and `state`, which imported cleanly, keeps its list.
const STATE: &str = "attempts: list[int] = []\n";
const MODULE: &str = indoc! {r#"
    from typing import Final

    from state import attempts

    SCALE: Final = 3
    counts: dict[str, int] = {}
    print("loading", __name__)
    attempts.append(0)
    print(SCALE // (len(attempts) - 1))


    def tally(word: str) -> int:
        counts[word] = counts.get(word, 0) + 1
        return counts[word] * SCALE


    def type(x: int, step: int = 1) -> int:
        return x + step


    def gen(_: int, __: int) -> int:
        return _ - __


    def describe(x: int) -> str:
        return f"{x!r} {x + 1}"


    def _hidden() -> int:
        return 0


    if __name__ == "__main__":
        print("main block")
"#};
const PYTHON_CALLER: &str = indoc! {r#"
    print("start")
    try:
        import libt
    except Exception as error:
        print(f"{error.__class__.__name__}: {error}")
    import libt

    print(libt.tally("x"), libt.tally("x"), libt.type(41, 1), libt.gen(5, 2))
    print(libt.describe(True), libt.describe(7), libt.type(True, True))
    print(libt.describe(2.5), libt.type(True, 5), libt.type(4, True))
"#};
const RUST_CALLER: &str = indoc! {r#"
    use libt::rt;

    fn main() {
        rt::println!("start");
        if let Err(error) = libt::__import__() {
            rt::println!("{error}");
        }
        let int = |n: i64| rt::PyNumber::from(rt::PyInt::from(n));
        let first = libt::tally("x".into()).unwrap();
        let second = libt::tally("x".into()).unwrap();
        let next = libt::r#type(int(41), int(1)).unwrap();
        let difference = libt::r#gen(int(5), int(2)).unwrap();
        rt::println!(
            "{} {} {} {}",
            first.to_str().unwrap(),
            second.to_str().unwrap(),
            next.to_str().unwrap(),
            difference.to_str().unwrap()
        );
        // A `bool` argument reaches the copy that keeps its kind.
        let truth = || rt::PyNumber::from(true);
        rt::println!(
            "{} {} {}",
            libt::describe(truth()).unwrap(),
            libt::describe(int(7)).unwrap(),
            libt::r#type(truth(), truth()).unwrap().to_str().unwrap()
        );
        // So do a `float`, and a `bool` beside an exact `int`.
        rt::println!(
            "{} {} {}",
            libt::describe(rt::PyNumber::from(2.5)).unwrap(),
            libt::r#type(truth(), int(5)).unwrap().to_str().unwrap(),
            libt::r#type(int(4), truth()).unwrap().to_str().unwrap()
        );
        // Module state belongs to the thread that called first.
        let error = std::thread::spawn(|| libt::tally("y".into()).map(drop))
            .join()
            .unwrap()
            .unwrap_err();
        assert!(error.to_string().starts_with("RuntimeError: "), "{error}");
    }
"#};

fn emit_library(dir: &Path, python: &str) -> String {
    fs::write(dir.join("state.py"), STATE).unwrap();
    fs::write(dir.join("libt.py"), MODULE).unwrap();
    support::stdout(super::differential::ferropy(dir, "check").args([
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
    let library = dir.join("lib.rs");
    let rlib = dir.join("liblibt.rlib");
    fs::write(&library, rust).unwrap();
    support::stdout(
        Command::new("rustc")
            .args(runtime_args())
            .args(["--crate-type=rlib", "--crate-name=libt"])
            .arg(&library)
            .arg("-o")
            .arg(&rlib),
    );
    let caller = dir.join("caller.rs");
    let program = dir.join(support::exe("caller"));
    fs::write(&caller, RUST_CALLER).unwrap();
    support::stdout(
        Command::new("rustc")
            .args(runtime_args())
            .arg(format!("--extern=libt={}", rlib.display()))
            .arg(&caller)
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
        fs::write(dir.join("caller.py"), PYTHON_CALLER).unwrap();
        let python = cpython(version, &dir.join("caller.py"));
        assert!(python.status.success(), "{python:?}");
        let python = String::from_utf8(python.stdout).unwrap();
        assert_eq!(call_library(&dir, &rust), python, "{version}");
        if version == SNAPSHOT_RELEASE {
            snapshot = Some(rust);
        }
    }
    insta::assert_snapshot!(snapshot.unwrap());
}

#[test]
fn library_rejections() {
    let dir = support::test_dir();
    let check = |file: &str, source: &str, input: &str| {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        let output = super::differential::ferropy(&dir, "check")
            .args(["--lib", "--output-format", "concise", input])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };

    let error = check("named.py", "def self() -> int:\n    return 1\n", "named.py");
    insta::assert_snapshot!(error, @"
    named.py:1:5: error[unsupported-syntax] a library function named `self` is not supported
    named.py:1:5: info[fallback] `self` needs the interpreter: it has an error
    ");
    assert!(!dir.join(".ferropy").exists());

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

// A Rust project depends on the printed directory by path. A library has no
// binary, so `-o` does not apply.
#[test]
fn build_library_command() {
    let dir = support::test_dir();
    support::lock(&dir, "libt.lib");
    fs::write(dir.join("state.py"), STATE).unwrap();
    fs::write(dir.join("libt.py"), MODULE).unwrap();
    let output =
        support::stdout(super::differential::ferropy(&dir, "build").args(["--lib", "libt.py"]));
    assert_eq!(
        Path::new(output.trim()),
        Path::new(".ferropy").join("libt.lib")
    );
    let manifest = fs::read_to_string(dir.join(".ferropy/libt.lib/Cargo.toml")).unwrap();
    assert!(manifest.contains("name = \"libt\""), "{manifest}");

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
