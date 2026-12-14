//! Library output: Rust code calls a module's functions as Python code that
//! imports the module does.

use std::{fs, path::Path, process::Command};

use indoc::indoc;

use super::{PYTHONS, binary, cpython, optimized, run, runtime_args, support};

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
        // Module state belongs to the thread that called first.
        let error = std::thread::spawn(|| libt::tally("y".into()).map(drop))
            .join()
            .unwrap()
            .unwrap_err();
        assert!(error.to_string().starts_with("RuntimeError: "), "{error}");
    }
"#};

// Check `libt.py` as a library for `python` and return its crate root.
fn emit_library(dir: &Path, python: &str) -> String {
    fs::write(dir.join("state.py"), STATE).unwrap();
    fs::write(dir.join("libt.py"), MODULE).unwrap();
    run(super::ferropy(dir, "check").args([
        "--lib",
        "--output-format",
        "concise",
        "--python-version",
        python,
        "libt.py",
    ]));
    fs::read_to_string(dir.join(".ferropy/libt.lib/src/lib.rs")).unwrap()
}

// Compile the library and a Rust program that calls it, and return the
// program's output.
fn call_library(dir: &Path, rust: &str) -> String {
    let library = dir.join("lib.rs");
    let rlib = dir.join("liblibt.rlib");
    fs::write(&library, rust).unwrap();
    run(Command::new("rustc")
        .args(runtime_args())
        .args(["--crate-type=rlib", "--crate-name=libt"])
        .arg(&library)
        .arg("-o")
        .arg(&rlib));
    let caller = dir.join("caller.rs");
    let program = dir.join(binary("caller"));
    fs::write(&caller, RUST_CALLER).unwrap();
    run(Command::new("rustc")
        .args(runtime_args())
        .arg(format!("--extern=libt={}", rlib.display()))
        .arg(&caller)
        .arg("-o")
        .arg(&program));
    run(&mut Command::new(program))
}

// The library runs its module's code once, as `import libt` does, under the
// module's own name, and again after the code raised. A Rust keyword names a
// function with a raw identifier, and names starting with `_` stay private.
#[test]
fn library_calls_match_importing_the_module() {
    let mut snapshot = None;
    for version in PYTHONS {
        let dir = support::test_dir();
        let rust = emit_library(&dir, version);
        fs::write(dir.join("caller.py"), PYTHON_CALLER).unwrap();
        let python = cpython(version, &dir.join("caller.py"));
        assert!(python.status.success(), "{python:?}");
        let python = String::from_utf8(python.stdout).unwrap();
        assert_eq!(call_library(&dir, &rust), python, "{version}");
        snapshot.get_or_insert(rust);
    }
    insta::assert_snapshot!("library", snapshot.unwrap());
}

#[test]
fn library_rejections() {
    let dir = support::test_dir();
    let check = |file: &str, source: &str, input: &str| {
        let path = dir.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        let output = super::ferropy(&dir, "check")
            .args(["--lib", "--output-format", "concise", input])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{output:?}");
        String::from_utf8(output.stderr).unwrap()
    };

    let error = check("named.py", "def self() -> int:\n    return 1\n", "named.py");
    assert!(
        error.contains("a library function named `self` is not supported"),
        "{error}"
    );
    assert!(!error.contains("internal error"), "{error}");
    assert!(!dir.join(".ferropy").exists());

    // Python cannot import a module whose file name is not an identifier.
    let error = check("my-lib.py", "print(1)\n", "my-lib.py");
    assert!(error.contains("`my-lib` is not a module name"), "{error}");
    let error = check("pkg/__main__.py", "print(1)\n", "pkg");
    assert!(error.contains("a library is one module"), "{error}");
}

// `build --lib` builds the crate with Cargo and prints its directory, which a
// Rust project depends on by path. A library has no binary to name.
#[test]
fn build_library_command() {
    let dir = support::test_dir();
    support::lock(&dir, "libt.lib");
    fs::write(dir.join("state.py"), STATE).unwrap();
    fs::write(dir.join("libt.py"), MODULE).unwrap();
    let mut build = support::ferropy(&dir);
    build.args(["build", "--lib", "libt.py"]);
    if !optimized() {
        build.arg("--debug");
    }
    let output = run(&mut build);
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
