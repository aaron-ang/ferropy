// Programs the strict gate rejects run the functions that ty proves as
// native code and the rest from source, and must behave as CPython runs
// them, on every supported release. Each build links CPython again, so the
// tests build few binaries.

use std::{
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use indoc::indoc;

use crate::support::{self, Program, per_release};

// Far above the seconds a run takes, so only a hang reaches it.
const DEADLINE: Duration = Duration::from_mins(2);

per_release!(runs_like_cpython);
per_release!(warns_like_cpython);
per_release!(["3.14t" python_3_14t]: runs_free_threaded_from_source);

// Build `program` in `dir` and return the binary and the build's warning.
fn build(dir: &Path, program: &Program, python: &str) -> (PathBuf, String) {
    program.write(dir);
    let output = support::ferropy(dir)
        .env_remove("VIRTUAL_ENV")
        .env_remove("CONDA_PREFIX")
        .args([
            "build",
            "--fallback",
            "--python-version",
            python,
            program.entry(),
        ])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{error}");
    let stem = Path::new(program.entry()).file_stem().unwrap();
    let binary = dir.join(support::exe(stem.to_str().unwrap()));
    (binary, error)
}

// Native arithmetic, comparisons, f-strings, collections, attributes,
// recursion and loops, the errors they raise, and a function of another
// module. Python 3.11 has no function watchers, so the whole program runs
// from source there.
fn runs_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("mixed", "program.py");
    let (binary, warning) = build(&dir, &program, python);
    // The count proves that the other units run natively. Update it when
    // the fixture's functions change.
    let expected = if python == "3.11" {
        "so it runs in the embedded CPython interpreter"
    } else {
        "so 10 of its 42 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    let native = support::run_within(&mut Command::new(&binary), DEADLINE)
        .unwrap_or_else(|stderr| panic!("{stderr}"));
    let cpython = support::run_within(
        support::cpython(python)
            .current_dir(&dir)
            .arg(program.entry()),
        DEADLINE,
    )
    .unwrap_or_else(|stderr| panic!("{stderr}"));
    assert_eq!(
        support::Outcome::of(&native),
        support::Outcome::of(&cpython),
        "{python}: {}",
        String::from_utf8_lossy(&native.stderr)
    );
    // The uncaught error comes from `divide`, whose native body adds no
    // frame to the traceback: only the source's frame names it.
    let frame = ", in divide";
    let native = String::from_utf8_lossy(&native.stderr);
    assert_eq!(
        native.contains(frame),
        python == "3.11",
        "{python}: {native}"
    );
    assert!(String::from_utf8_lossy(&cpython.stderr).contains(frame));
}

// The module of a native function warns about its source once, as CPython
// does, since the build compiles the code that the binary compares each
// new function's code with. The module has a future import, which the
// build's compile must apply as the import's does. A repeated warning
// comes before the last line, so this compares the whole stderr. 3.11 runs
// nothing natively and hides the invalid escape's `DeprecationWarning` by
// default.
fn warns_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("warnings", "program.py");
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so it runs in the embedded CPython interpreter"
    } else {
        "so 3 of its 5 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    // A module compiled on an earlier run loads from its bytecode and warns
    // about nothing, so the binary unpacks into a cache of its own.
    let native = support::run_within(
        Command::new(&binary).env("FERROPY_CACHE_DIR", dir.join("cache")),
        DEADLINE,
    )
    .unwrap_or_else(|stderr| panic!("{stderr}"));
    let cpython = support::run_within(
        support::cpython(python)
            .current_dir(&dir)
            .arg(program.entry()),
        DEADLINE,
    )
    .unwrap_or_else(|stderr| panic!("{stderr}"));
    assert_eq!(
        support::Outcome::of(&native),
        support::Outcome::of(&cpython),
        "{python}"
    );
    let cpython_stderr = String::from_utf8_lossy(&cpython.stderr);
    assert_eq!(
        cpython_stderr.contains("SyntaxWarning"),
        python != "3.11",
        "{cpython_stderr}"
    );
    assert_eq!(
        String::from_utf8_lossy(&native.stderr),
        cpython_stderr,
        "{python}"
    );
    // The imported module's code is the code the build compiled: `fail`
    // runs natively, and its body adds no frame to the traceback.
    let frame = ", in fail";
    let native = support::run_within(
        Command::new(&binary)
            .env("FERROPY_CACHE_DIR", dir.join("cache"))
            .env("FAIL", "1"),
        DEADLINE,
    )
    .unwrap_or_else(|stderr| panic!("{stderr}"));
    let native = String::from_utf8_lossy(&native.stderr);
    assert_eq!(
        native.contains(frame),
        python == "3.11",
        "{python}: {native}"
    );
    let cpython = support::run_within(
        support::cpython(python)
            .current_dir(&dir)
            .env("FAIL", "1")
            .arg(program.entry()),
        DEADLINE,
    )
    .unwrap_or_else(|stderr| panic!("{stderr}"));
    assert!(String::from_utf8_lossy(&cpython.stderr).contains(frame));
}

// Native code does not run on the free-threaded build yet.
fn runs_free_threaded_from_source(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(indoc! {"
        def native(x: int) -> int:
            return x + 1


        def untyped(x):
            return x


        print(native(1))
    "});
    let (_, warning) = build(&dir, &program, python);
    assert!(
        warning.contains("so it runs in the embedded CPython interpreter"),
        "{warning}"
    );
}
