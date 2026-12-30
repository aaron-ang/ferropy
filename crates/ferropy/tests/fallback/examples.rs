use std::{env, fs, path::Path, process::Command};

use crate::support::{self, per_release};

per_release!(default: workflows);

fn workflows(python: &str) {
    let dir = support::test_dir();
    let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples");
    for name in [
        "native/fibonacci.py",
        "fallback/report.py",
        "library/finance.py",
        "rust-library/Cargo.toml",
        "rust-library/src/main.rs",
        "python-extension/caller.py",
        "c-abi/caller.c",
    ] {
        let destination = dir.join(name);
        fs::create_dir_all(destination.parent().unwrap()).unwrap();
        fs::copy(examples.join(name), destination).unwrap();
    }
    native(&dir, python);
    fallback(&dir, python);
    libraries(&dir, python);
}

fn compiler(dir: &Path, python: &str, command: &str) -> Command {
    let mut compiler = support::ferropy(dir);
    compiler.args([command, "--debug", "--python-version", python]);
    compiler
}

fn assert_output(command: &mut Command, expected: &str) {
    assert_eq!(
        support::stdout(command).replace("\r\n", "\n"),
        expected.replace("\r\n", "\n"),
        "{command:?}",
    );
}

fn native(dir: &Path, python: &str) {
    let input = "native/fibonacci.py";
    support::lock(&dir.join("native"), "fibonacci");
    let package = Path::new(env!("CARGO_MANIFEST_DIR")).join("python");
    let expected = support::stdout(
        support::cpython(python)
            .current_dir(dir)
            .env("PYTHONPATH", &package)
            .arg(input),
    );
    assert_output(
        compiler(dir, python, "run").args(["--strict", input]),
        &expected,
    );
    // The marked functions compile, so the fallback build succeeds.
    assert_output(compiler(dir, python, "run").arg(input), &expected);
    let binary = dir.join(support::exe("fibonacci"));
    support::stdout(
        compiler(dir, python, "build")
            .args(["--strict", "-o"])
            .arg(&binary)
            .arg(input),
    );
    assert_output(&mut Command::new(binary), &expected);
}

fn fallback(dir: &Path, python: &str) {
    let input = "fallback/report.py";
    support::lock(&dir.join("fallback"), "report");
    let expected = support::stdout(
        support::cpython(python)
            .current_dir(dir)
            .args([input, "hello", "world"]),
    );
    assert_output(
        compiler(dir, python, "run").args([input, "--", "hello", "world"]),
        &expected,
    );
}

fn libraries(dir: &Path, python: &str) {
    let expected = support::stdout(
        support::cpython(python)
            .current_dir(dir)
            .env(
                "PYTHONPATH",
                env::join_paths([
                    dir.join("library"),
                    Path::new(env!("CARGO_MANIFEST_DIR")).join("python"),
                ])
                .unwrap(),
            )
            .arg("python-extension/caller.py"),
    );
    rust_library(dir, python, &expected);
    python_extension(dir, python, &expected);
    c_library(dir, python, &expected);
}

fn rust_library(dir: &Path, python: &str, expected: &str) {
    support::lock(&dir.join("library"), "finance.lib");
    support::stdout(compiler(dir, python, "build").args(["--lib", "library/finance.py"]));
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock"),
        dir.join("rust-library/Cargo.lock"),
    )
    .unwrap();
    support::stdout(Command::new(env!("CARGO")).current_dir(dir).args([
        "fmt",
        "--manifest-path",
        "rust-library/Cargo.toml",
        "--check",
    ]));
    assert_output(
        Command::new(env!("CARGO"))
            .current_dir(dir)
            .args([
                "run",
                "--offline",
                "--manifest-path",
                "rust-library/Cargo.toml",
            ])
            .arg("--target-dir")
            .arg(support::target()),
        expected,
    );
}

fn python_extension(dir: &Path, python: &str, expected: &str) {
    support::lock(&dir.join("library"), "finance.python");
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    let output = dir.join("python-extension");
    support::stdout(
        compiler(dir, python, "build")
            .env("PYO3_PYTHON", executable.trim())
            .args(["--python", "-o"])
            .arg(&output)
            .arg("library/finance.py"),
    );
    assert_output(
        support::cpython(python)
            .current_dir(dir)
            .env("PYTHONPATH", &output)
            .arg("python-extension/caller.py"),
        expected,
    );
}

fn c_library(dir: &Path, python: &str, expected: &str) {
    support::lock(&dir.join("library"), "finance.c-abi");
    let output = dir.join("c-abi");
    support::stdout(
        compiler(dir, python, "build")
            .args(["--c-abi", "-o"])
            .arg(&output)
            .arg("library/finance.py"),
    );
    let client = support::compile_c_client(&output, &output.join("caller.c"), "finance");
    assert_output(&mut Command::new(client), expected);
}
