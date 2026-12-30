//! Run programs as native binaries and under `CPython`, and compare what they do.

use std::{
    ffi::OsStr,
    fs, io, iter,
    path::Path,
    process::{Command, Output},
};

use proc_macro2::{Literal, TokenTree};
use syn::{Item, LitStr};

use super::native;
use crate::support::{self, Invocation, Program, RELEASES, SNAPSHOT_RELEASE};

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
    execute_with(dir, &program.into(), python, Invocation::default())
}

// As `execute`, with the arguments and standard input of `invocation` for
// both the native binary and CPython.
pub fn execute_with(
    dir: &Path,
    program: &Program,
    python: &str,
    invocation: Invocation,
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

    let expected = support::run_with(
        &mut cpython_command(python, dir.join(program.entry())),
        invocation,
    );

    let rust = support::generated_rust(dir, program.entry());
    let native = support::run_with(&mut native::native(dir, &rust, python), invocation);
    (rust, expected, native)
}

// Run `program` natively without CPython, for behavior that differs from
// CPython on purpose, and check what it prints.
pub fn native_prints(program: impl Into<Program>, python: &str, expected: &str) {
    native_prints_with(program, python, Invocation::default(), expected);
}

// As `native_prints`, with the arguments and standard input of `invocation`.
pub fn native_prints_with(
    program: impl Into<Program>,
    python: &str,
    invocation: Invocation,
    expected: &str,
) {
    run_native(&program.into(), python, invocation, |output| {
        assert!(output.status.success(), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            support::text_mode(expected)
        );
    });
}

// Run `program` as `native_prints` does, and check that it fails with
// `fragment` in its standard error.
pub fn native_fails(program: impl Into<Program>, python: &str, fragment: &str) {
    run_native(&program.into(), python, Invocation::default(), |output| {
        assert!(!output.status.success(), "{output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains(fragment), "{stderr}");
    });
}

// Run `program` as `native_prints` does, and check that its standard error is
// `expected` and that it exits with status 1, as an uncaught exception does.
pub fn native_stderr(program: impl Into<Program>, python: &str, expected: &str) {
    run_native(&program.into(), python, Invocation::default(), |output| {
        assert_eq!(output.status.code(), Some(1), "{output:?}");
        assert_eq!(
            String::from_utf8_lossy(&output.stderr),
            support::text_mode(expected)
        );
    });
}

// The test directory lives until `check_output` returns, so a failed check keeps
// the generated files.
fn run_native(
    program: &Program,
    python: &str,
    invocation: Invocation,
    check_output: impl FnOnce(&Output),
) {
    let dir = support::test_dir();
    let checked = check(&dir, program, python);
    assert!(checked.status.success(), "{checked:?}");
    let rust = support::generated_rust(&dir, program.entry());
    let output = support::run_with(&mut native::native(&dir, &rust, python), invocation);
    check_output(&output);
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

// Compare stdout, the exit status and the type of any exception on every
// release, and require CPython to raise on at least one. The native
// runtime words its messages one way for every release, so only the type
// has to match.
#[track_caller]
pub fn compare_error(program: impl Into<Program>) {
    compare_error_with(program, Invocation::default());
}

// As `compare_error`, with the arguments and standard input of `invocation`.
#[track_caller]
pub fn compare_error_with(program: impl Into<Program>, invocation: Invocation) {
    let program = program.into();
    let dir = support::test_dir();
    let mut raised = false;
    for version in RELEASES {
        let (_, python, native) = execute_with(&dir, &program, version, invocation);
        raised |= !python.status.success();
        assert_eq!(
            Ending::of(&native),
            Ending::of(&python),
            "{program:?} on {version}\n{}",
            errors(&native, &python)
        );
    }
    assert!(raised, "{program:?} raises on no release");
}

// What both runs wrote to stderr, for the message of a failed comparison.
fn errors(native: &Output, python: &Output) -> String {
    let [native, python] = [native, python].map(|run| String::from_utf8_lossy(&run.stderr));
    format!("native stderr:\n{native}\nCPython stderr:\n{python}")
}

// Compare stdout, the exit status and the last line of stderr on every
// release, for a program that ends with an exception whose message is its
// own.
#[track_caller]
pub fn compare_report(program: impl Into<Program>) {
    let program = program.into();
    let dir = support::test_dir();
    for version in RELEASES {
        let (_, python, native) = execute_with(&dir, &program, version, Invocation::default());
        let errors = errors(&native, &python);
        let [python, native] = [python, native].map(|output| {
            let stderr = String::from_utf8_lossy(&output.stderr);
            (
                output.status.code(),
                String::from_utf8_lossy(&output.stdout).into_owned(),
                stderr.lines().last().unwrap_or_default().to_owned(),
            )
        });
        assert_eq!(native, python, "{program:?} on {version}\n{errors}");
    }
}

// Compare stdout, stderr and the exit status on every release, for a program
// that ends with `SystemExit`.
#[track_caller]
pub fn compare_exit(program: impl Into<Program>) {
    let program = program.into();
    let dir = support::test_dir();
    for version in RELEASES {
        let (_, python, native) = execute(&dir, &program, version);
        assert_eq!(native, python, "{program:?} on {version}");
    }
}

// What a run printed, its exit status and the type of the exception it
// ended with, if any.
#[derive(Debug, PartialEq, Eq)]
struct Ending {
    stdout: String,
    code: Option<i32>,
    exception: Option<String>,
}

impl Ending {
    fn of(output: &Output) -> Self {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("panicked"), "{stderr}");
        let exception = (!output.status.success()).then(|| {
            let last = stderr.lines().last().unwrap_or_default();
            last.split_once(':')
                .map_or(last, |(class, _)| class)
                .to_owned()
        });
        Self {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            code: output.status.code(),
            exception,
        }
    }
}

// Run `program` natively and under CPython on every release, and require
// both to succeed with the same stdout.
pub fn compare(program: impl Into<Program>) {
    compare_output(
        &program.into(),
        &RELEASES,
        ordered,
        exact,
        Invocation::default(),
    );
}

// As `compare`, with the arguments and standard input of `invocation`.
pub fn compare_with(program: impl Into<Program>, invocation: Invocation) {
    compare_output(&program.into(), &RELEASES, ordered, exact, invocation);
}

// As `compare`, on `release` and later ones, for a program whose syntax or
// library earlier releases lack.
pub fn compare_since(release: &str, program: impl Into<Program>) {
    let first = RELEASES.iter().position(|&known| known == release);
    let releases = &RELEASES[first.expect("a supported release")..];
    compare_output(
        &program.into(),
        releases,
        ordered,
        exact,
        Invocation::default(),
    );
}

// As `compare`, on the releases before `release`, for a program that later
// releases do not accept.
pub fn compare_before(release: &str, program: impl Into<Program>) {
    let end = RELEASES.iter().position(|&known| known == release);
    let releases = &RELEASES[..end.expect("a supported release")];
    compare_output(
        &program.into(),
        releases,
        ordered,
        exact,
        Invocation::default(),
    );
}

// As `compare`, but sort each set display in the stdout, since sets print
// in no fixed order.
pub fn compare_unordered(program: impl Into<Program>) {
    compare_output(
        &program.into(),
        &RELEASES,
        support::unordered,
        exact,
        Invocation::default(),
    );
}

// As `compare`, but two tokens of the output that both parse as finite floats
// may differ by a relative 2**-49, since the native runtime's transcendental
// functions can differ from the C library's in the last digits. Every other
// token, including zeros, infinities, NaN and errors, must be equal.
pub fn compare_close(program: impl Into<Program>) {
    compare_output(
        &program.into(),
        &RELEASES,
        ordered,
        close,
        Invocation::default(),
    );
}

fn exact(native: &str, python: &str) -> bool {
    native == python
}

// Report whether the outputs agree up to the tolerance of `compare_close`.
fn close(native: &str, python: &str) -> bool {
    let (native, python) = (
        native.split('\n').collect::<Vec<_>>(),
        python.split('\n').collect::<Vec<_>>(),
    );
    native.len() == python.len()
        && native.iter().zip(&python).all(|(native, python)| {
            let tokens = |line: &str| {
                line.split(|c: char| c.is_whitespace() || ",()[]'".contains(c))
                    .filter(|token| !token.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            };
            let (native, python) = (tokens(native), tokens(python));
            native.len() == python.len()
                && native
                    .iter()
                    .zip(&python)
                    .all(|(native, python)| native == python || near(native, python))
        })
}

// Report whether two different tokens are finite floats that differ by at most
// a relative 2**-49. Zeros of opposite signs do not.
fn near(native: &str, python: &str) -> bool {
    let float = |token: &str| token.contains(['.', 'e']);
    if !(float(native) && float(python)) {
        return false;
    }
    match (native.parse::<f64>(), python.parse::<f64>()) {
        (Ok(native), Ok(python))
            if native.is_finite()
                && python.is_finite()
                && native.is_sign_negative() == python.is_sign_negative() =>
        {
            (native - python).abs() <= (2f64).powi(-49) * native.abs().max(python.abs())
        }
        _ => false,
    }
}

#[test]
fn close_accepts_only_last_digits() {
    assert!(close("x 0.1, (1.0)", "x 0.10000000000000002, (1.0)"));
    for (native, python) in [
        ("0.0", "-0.0"),
        ("0.0", "5e-324"),
        ("2", "2.0"),
        ("inf", "1.7976931348623157e+308"),
        ("nan", "1.0"),
        ("0.1", "0.1001"),
        ("1.0", "1.0\n1.0"),
    ] {
        assert!(!close(native, python), "{native} {python}");
    }
}

// As `compare`, and return the Rust for `SNAPSHOT_RELEASE`, without its
// top-level imports, release constant, allocator and `main`.
pub fn translation(program: impl Into<Program>) -> String {
    let rust = compare_output(
        &program.into(),
        &RELEASES,
        ordered,
        exact,
        Invocation::default(),
    )
    .expect("a translation runs on the snapshot release");
    let mut file = syn::parse_file(&rust).unwrap();
    let allocator = |item: &Item| matches!(item, Item::Static(item) if item.ident == "ALLOCATOR");
    // A program without it still prints the same, only slower.
    assert!(
        file.items.iter().any(allocator),
        "the runtime's allocator is missing:\n{rust}"
    );
    file.items.retain(|item| match item {
        Item::Use(_) => false,
        Item::Const(constant) => constant.ident != "PYTHON",
        Item::Static(_) => !allocator(item),
        Item::Fn(function) => function.sig.ident != "main",
        _ => true,
    });
    prettyplease::unparse(&file)
}

fn ordered(stdout: &str) -> String {
    assert!(
        !support::has_set(stdout),
        "compare a program that prints sets with `compare_unordered`, since \
         they print in no fixed order:\n{stdout}"
    );
    stdout.to_owned()
}

fn compare_output(
    program: &Program,
    releases: &[&str],
    canonical: fn(&str) -> String,
    same: fn(&str, &str) -> bool,
    invocation: Invocation,
) -> Option<String> {
    let mut rust = None;
    let dir = support::test_dir();
    for &version in releases {
        let (code, python, native) = execute_with(&dir, program, version, invocation);
        let [python, native] = [python, native].map(|output| {
            assert!(
                output.status.success(),
                "{program:?} on {version}\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
            canonical(
                &String::from_utf8(output.stdout)
                    .unwrap()
                    .replace("\r\n", "\n"),
            )
        });
        assert!(
            same(&native, &python),
            "{program:?} on {version}\n{}",
            first_differences(&native, &python)
        );
        if version == SNAPSHOT_RELEASE {
            rust = Some(snapshot_rust(&code, &dir));
        }
    }
    rust
}

// The first lines that differ, since a program can print thousands.
fn first_differences(native: &str, python: &str) -> String {
    let (mut native, mut python) = (native.split('\n'), python.split('\n'));
    iter::from_fn(|| match (native.next(), python.next()) {
        (None, None) => None,
        lines => Some(lines),
    })
    .enumerate()
    .filter(|(_, (native, python))| native != python)
    .take(20)
    .map(|(index, (native, python))| {
        format!(
            "line {}\n  native:  {}\n  CPython: {}\n",
            index + 1,
            native.unwrap_or("(none)"),
            python.unwrap_or("(none)")
        )
    })
    .collect::<Vec<_>>()
    .concat()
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

#[test]
fn a_mismatch_reports_only_the_lines_that_differ() {
    assert_eq!(
        first_differences("same\n1\n", "same\n2\nmore\n"),
        indoc::indoc! {"
            line 2
              native:  1
              CPython: 2
            line 3
              native:  
              CPython: more
            line 4
              native:  (none)
              CPython: 
        "}
    );
}

#[test]
fn unordered_output_sorts_only_set_displays() {
    assert_eq!(
        support::unordered("{3, 1, 2} {'b': 1, 'a': 2} frozenset({'y, x', 'a'})\n[{2, 1}] {} {"),
        "{1, 2, 3} {'b': 1, 'a': 2} frozenset({'a', 'y, x'})\n[{1, 2}] {} {"
    );
    assert_eq!(
        support::unordered("{1: {(2, 1), (1, 2)}}"),
        "{1: {(1, 2), (2, 1)}}"
    );
    assert!(support::has_set("x {1: {2, 1}}"));
    assert!(!support::has_set("{1: 2} {} {x} it's {"));
}

// Compare `program` and snapshot its Rust, named after the calling test.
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
