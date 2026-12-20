use std::{fs, path::Path};

use indoc::indoc;

use super::native;
use crate::support::{self, Program, per_release};

per_release!(imports_without_source);
per_release!(free_threaded_only: rejects_free_threaded);

fn imports_without_source(python: &str) {
    let dir = support::test_dir();
    Program::fixture("python_extension", "fastmath.py").write(&dir);
    let marker = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    let expected: Vec<_> = ["0", "1", "2"]
        .map(|optimize| {
            support::cpython(python)
                .current_dir(&dir)
                .env("PYTHONPATH", &marker)
                .env("PYTHONOPTIMIZE", optimize)
                .arg("caller.py")
                .output()
                .unwrap()
        })
        .into();
    for result in &expected {
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    support::lock(&dir, "fastmath.python");
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    let mut compiler = support::ferropy(&dir);
    compiler.arg("build");
    if !native::optimized() {
        compiler.arg("--debug");
    }
    let output = compiler
        .env("PYO3_PYTHON", executable.trim())
        .args(["--python", "--python-version", python, "fastmath.py"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fs::remove_file(dir.join("fastmath.py")).unwrap();
    if dir.join("__pycache__").exists() {
        fs::remove_dir_all(dir.join("__pycache__")).unwrap();
    }
    for (optimize, expected) in ["0", "1", "2"].into_iter().zip(expected) {
        let actual = support::cpython(python)
            .current_dir(&dir)
            .env_remove("PYTHONPATH")
            .env("PYTHONOPTIMIZE", optimize)
            .env("FERROPY_EXTENSION", "1")
            .arg("caller.py")
            .output()
            .unwrap();
        assert_eq!(
            support::Outcome::of(&actual),
            support::Outcome::of(&expected),
            "{python}, optimize={optimize}"
        );
    }
}

fn rejects_free_threaded(python: &str) {
    let error = support::rejection(
        "def value() -> int: return 1\n",
        &[
            "--python",
            "--python-version",
            python,
            "--output-format",
            "concise",
        ],
    );
    insta::allow_duplicates! {
        insta::assert_snapshot!(error, @"input.py:1:1: error[unsupported-syntax] a native extension for free-threaded Python is not supported");
    }
}

#[test]
fn reports_unsupported_extensions() {
    let error = support::rejection(
        indoc! {"
        from ferropy import export
        @export
        def values(*args: int) -> int:
            return 1
    "},
        &["--python", "--output-format", "concise"],
    );
    insta::assert_snapshot!(error, @"input.py:3:5: error[unsupported-syntax] a function with `*args` or `**kwargs` is not supported");
}

#[test]
fn rejects_external_build_configuration() {
    let dir = support::test_dir();
    fs::write(dir.join("value.py"), "def value() -> int: return 1\n").unwrap();
    let output = support::ferropy(&dir)
        .env("PYO3_CONFIG_FILE", dir.join("other-python.txt"))
        .args(["build", "--python", "value.py"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("unset it and select the interpreter with PYO3_PYTHON")
    );
    assert!(!dir.join(".ferropy").exists());
}
