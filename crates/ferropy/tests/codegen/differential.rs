//! Run programs as native binaries and under `CPython`, and compare what they do.

use std::{
    ffi::OsStr,
    fmt::Write as _,
    fs, io,
    path::Path,
    process::{Command, Output},
};

use proc_macro2::{Literal, TokenTree};
use syn::LitStr;

use super::native;
use crate::support::{self, Program, RELEASES, SNAPSHOT_RELEASE};

pub fn ferropy(dir: &Path, command: &str) -> Command {
    let mut ferropy = support::ferropy(dir);
    ferropy.arg(command);
    if !native::optimized() && command != "check" {
        ferropy.arg("--debug");
    }
    ferropy
}

// Write `program` to `dir` and check its entry file, which writes its Cargo
// package without compiling it.
pub fn check(dir: &Path, program: &Program, python: &str) -> Output {
    program.write(dir);
    ferropy(dir, "check")
        .args([
            "--output-format",
            "concise",
            "--python-version",
            python,
            program.entry(),
        ])
        .output()
        .unwrap()
}

// Run `program` natively and under CPython in `dir`, which the test owns
// across releases, so they share one native binary and a failing assertion
// keeps the files.
pub fn execute(dir: &Path, program: impl Into<Program>, python: &str) -> (String, Output, Output) {
    execute_with(dir, &program.into(), python, cpython)
}

pub fn execute_with(
    dir: &Path,
    program: &Program,
    python: &str,
    run_python: impl FnOnce(&str, &Path) -> Output,
) -> (String, Output, Output) {
    // Each release must write its own Rust, not leave the last release's.
    let entry = Path::new(program.entry());
    match fs::remove_dir_all(dir.join(entry.parent().unwrap()).join(".ferropy")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => panic!("{error}"),
        _ => {}
    }
    let output = check(dir, program, python);
    assert!(
        output.status.success(),
        "{program:?}\n{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let expected = run_python(python, &dir.join(program.entry()));

    let rust = support::generated_rust(dir, program.entry());
    let native = native::native(dir, &rust, python).output().unwrap();
    (rust, expected, native)
}

pub fn cpython(version: &str, script: &Path) -> Output {
    cpython_command(version, script)
        .output()
        .unwrap_or_else(|error| panic!("CPython {version} must be installed: {error}"))
}

// The command that runs `script` with CPython `version`. Native programs
// write UTF-8, which CPython on Windows writes only in its UTF-8 mode.
pub fn cpython_command(version: &str, script: impl AsRef<OsStr>) -> Command {
    let mut python = support::cpython(version);
    python.env("PYTHONUTF8", "1").arg(script);
    python
}

pub fn compare_error(program: impl Into<Program>, class: &str) {
    let program = program.into();
    let dir = support::test_dir();
    for version in RELEASES {
        let (_, python, native) = execute(&dir, &program, version);
        assert_eq!(native.stdout, python.stdout, "{program:?} on {version}");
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
pub fn compare_messages(source: &str) {
    let dir = support::test_dir();
    for version in RELEASES {
        let (_, python, native) = execute(&dir, source, version);
        assert_eq!(
            support::Outcome::of(&native),
            support::Outcome::of(&python),
            "{source} on {version}"
        );
    }
}

// Run `program` natively and under CPython on every release, require both
// to succeed with the same stdout, and render the snapshot: the modules,
// the stdout, once per group of releases that print the same, and the Rust
// for `SNAPSHOT_RELEASE`.
pub fn translation(program: impl Into<Program>) -> String {
    let program = program.into();
    let mut rust = None;
    let mut outputs: Vec<(Vec<&str>, String)> = Vec::new();
    let dir = support::test_dir();
    for version in RELEASES {
        let (code, python, native) = execute(&dir, &program, version);
        for output in [&python, &native] {
            assert!(
                output.status.success(),
                "{program:?} on {version}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let stdout = String::from_utf8(native.stdout).unwrap();
        assert_eq!(
            stdout,
            String::from_utf8(python.stdout).unwrap(),
            "{program:?} on {version}"
        );
        let stdout = stdout.replace("\r\n", "\n");
        match outputs.iter_mut().find(|(_, output)| *output == stdout) {
            Some((versions, _)) => versions.push(version),
            None => outputs.push((vec![version], stdout)),
        }
        if version == SNAPSHOT_RELEASE {
            rust = Some(snapshot_rust(&code, &dir));
        }
    }
    let rust = rust.unwrap();

    let mut translation = String::new();
    let single = program.modules().count() == 1;
    for (path, source) in program.modules() {
        let source = source.strip_suffix('\n').unwrap_or(source);
        if single {
            write!(translation, "```python\n{source}\n```\n\n").unwrap();
        } else {
            write!(translation, "```python\n# {path}\n{source}\n```\n\n").unwrap();
        }
    }
    let label = |versions: &[&str]| {
        if outputs.len() == 1 {
            String::new()
        } else {
            format!(" {}", versions.join(" "))
        }
    };
    for (versions, stdout) in &outputs {
        let newline = if stdout.is_empty() || stdout.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        let label = label(versions);
        write!(translation, "```output{label}\n{stdout}{newline}```\n\n").unwrap();
    }
    let rust_source = rust.strip_suffix('\n').unwrap_or(&rust);
    write!(translation, "```rust\n{rust_source}\n```").unwrap();
    translation
}

pub fn snapshot_rust(rust: &str, dir: &Path) -> String {
    let dir = dunce::canonicalize(dir).unwrap();
    let tokens = native::map_tokens(rust.parse().unwrap(), &mut |token| {
        if let TokenTree::Literal(literal) = &token
            && let Ok(string) = syn::parse2::<LitStr>(TokenTree::Literal(literal.clone()).into())
            && let Ok(relative) = Path::new(&string.value()).strip_prefix(&dir)
        {
            return TokenTree::Literal(Literal::string(
                &relative.to_string_lossy().replace('\\', "/"),
            ));
        }
        token
    });
    prettyplease::unparse(&syn::parse2(tokens).unwrap())
}

#[test]
fn snapshots_redact_paths_inside_macros_and_expressions() {
    let dir = support::test_dir();
    let file = dir.join("source.py");
    let code = format!("fn main() {{ consume({file:?}); println!(\"{{}}\", {file:?}); }}");
    assert_eq!(
        snapshot_rust(&code, &dir),
        indoc::indoc! {r#"
        fn main() {
            consume("source.py");
            println!("{}", "source.py");
        }
    "#}
    );
}

// Snapshot the translation of `program`, named after the calling test.
macro_rules! assert_translation {
    ($program:expr) => {{
        let translation = $crate::differential::translation($program);
        insta::assert_snapshot!(translation);
    }};
}
pub(crate) use assert_translation;

// The concise errors that `check` and `build` both report for a program the
// strict gate rejects, without the fallback notes, which
// tests/diagnostics.rs covers.
pub fn rejected(program: impl Into<Program>) -> String {
    support::errors(&support::rejection(
        program,
        &[
            "--output-format",
            "concise",
            "--python-version",
            SNAPSHOT_RELEASE,
        ],
    ))
}

// Run a program that fails on every release and check that the native
// program ends with CPython's error message. CPython's traceback may add a
// suggestion for a misspelled name, which is not part of the message.
pub fn compare_program_message(program: impl Into<Program>, message: &str) {
    let program = program.into();
    let suggestion = format!("{message}. Did you mean");
    let dir = support::test_dir();
    for version in RELEASES {
        let (_, python, native) = execute(&dir, &program, version);
        assert_eq!(native.stdout, python.stdout, "{program:?} on {version}");
        for output in [python, native] {
            let error = String::from_utf8(output.stderr).unwrap();
            let last = error.lines().last().unwrap_or_default();
            assert!(!output.status.success(), "{program:?} on {version}");
            assert!(
                last == message || last.starts_with(&suggestion),
                "{version}: {error}"
            );
        }
    }
}
