// Keep mixed fixtures consolidated: every binary links CPython.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use ferropy::{build, diagnostics::Rejection};
use indoc::indoc;
use ruff_db::system::SystemPath;

use crate::support::{self, Program, per_release};

use super::common::try_build_with;

// Far above the seconds a run takes, so only a hang reaches it.
const DEADLINE: Duration = Duration::from_mins(2);

per_release!(runs_like_cpython);
per_release!(free_threaded: recursive_errors_like_cpython);
per_release!(warns_like_cpython);
per_release!(tracebacks_like_cpython);
per_release!(frames_like_cpython);
per_release!(classes_like_cpython);
per_release!(loops_like_cpython);
per_release!(collections_like_cpython);
per_release!(unpacking_like_cpython);
per_release!(drop_order_like_cpython);
per_release!(drops_in_handlers_like_cpython);
per_release!(identity_like_cpython);
per_release!(decorators_like_cpython);
per_release!(except_star_like_cpython);
per_release!(hidden_operator_methods_like_cpython);
per_release!(global_lifetime_like_cpython);
per_release!(native_lists_like_cpython);
per_release!(exhaustive_cases_like_cpython);
per_release!(boolean_boundaries_like_cpython);
per_release!(mutable_projections_like_cpython);
per_release!(self_unions_like_cpython);
per_release!(stale_attributes_like_cpython);
per_release!(dynamic_attributes_like_cpython);
per_release!(reflected_list_updates_like_cpython);
per_release!(math_functions_like_cpython);
per_release!(rejected_definitions_like_cpython);
per_release!(local_classes_like_cpython);
per_release!(type_variable_tests_like_cpython);
per_release!(["3.12" python_3_12, "3.13" python_3_13, "3.14" python_3_14, "3.15" python_3_15]: generics_like_cpython);
per_release!(["3.14t" python_3_14t]: runs_free_threaded_from_source);
per_release!(["3.15" python_3_15]: unpacking_in_comprehensions_like_cpython);
per_release!(emits_native_sources);
per_release!(includes_like_cpython);
per_release!(checks_includes_as_the_build);
per_release!(free_threaded: native_markers_require_native_code);

fn build(dir: &Path, program: &Program, python: &str) -> (PathBuf, String) {
    program.write(dir);
    let output = support::ferropy(dir)
        .env_remove("VIRTUAL_ENV")
        .env_remove("CONDA_PREFIX")
        .args(["build", "--python-version", python, program.entry()])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{error}");
    let stem = Path::new(program.entry()).file_stem().unwrap();
    let binary = dir.join(support::exe(stem.to_str().unwrap()));
    (binary, error)
}

// Python 3.11 lacks function watchers and runs this fixture from source.
fn runs_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("mixed", "program.py");
    let (binary, warning) = build(&dir, &program, python);
    // The count proves that the other units run natively. Update it when
    // the fixture's functions change.
    let expected = if python == "3.11" {
        "so all 71 of its 71 units run from source in the embedded CPython interpreter"
    } else {
        "so 12 of its 71 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    for optimize in ["0", "1", "2"] {
        let native = support::run_within(
            Command::new(&binary).env("PYTHONOPTIMIZE", optimize),
            DEADLINE,
        )
        .unwrap_or_else(|stderr| panic!("{stderr}"));
        let cpython = support::run_within(
            support::cpython(python)
                .current_dir(&dir)
                .env("PYTHONOPTIMIZE", optimize)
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
        // The uncaught error comes from `divide`, whose native body adds the
        // traceback entry that its source's frame adds.
        let frame = ", in divide";
        let native = String::from_utf8_lossy(&native.stderr);
        assert!(native.contains(frame), "{python}: {native}");
        assert!(String::from_utf8_lossy(&cpython.stderr).contains(frame));
    }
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
        "so all 5 of its 5 units run from source in the embedded CPython interpreter"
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
    // runs natively, and its body adds its traceback entry.
    let frame = ", in fail";
    let native = support::run_within(
        Command::new(&binary)
            .env("FERROPY_CACHE_DIR", dir.join("cache"))
            .env("FAIL", "1"),
        DEADLINE,
    )
    .unwrap_or_else(|stderr| panic!("{stderr}"));
    let native = String::from_utf8_lossy(&native.stderr);
    assert!(native.contains(frame), "{python}: {native}");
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

// An exception that leaves a native body has the traceback entry that
// CPython gives it: its line, the line's text, the carets under the
// operation that raised and the frame's name. The program prints caught
// tracebacks and the frames' names and lines, and ends with an uncaught
// chained exception. The entries and their carets come before the last
// line, so this compares the whole stdout and stderr. 3.11 runs nothing
// natively.
fn tracebacks_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/tracebacks.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 30 of its 30 units run from source in the embedded CPython interpreter"
    } else {
        "so 2 of its 30 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// Functions that read their caller's frame read that of the function that
// calls them, whatever kind of callable hides them. The frames of
// tracebacks from native bodies have the callers, positions and variables
// that CPython gives them. 3.11 runs nothing natively.
fn frames_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/frames.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 70 of its 70 units run from source in the embedded CPython interpreter"
    } else {
        "so 32 of its 70 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// Methods of top-level classes run natively: they read and write their
// instance's attributes, call each other and the methods they override,
// and see a method that the top level replaces later. The program ends
// with an uncaught error from a native method, after a caught one whose
// traceback it prints, so this compares the whole stdout and stderr. 3.11
// runs nothing natively.
fn classes_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/classes.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 23 of its 23 units run from source in the embedded CPython interpreter"
    } else {
        "so 1 of its 23 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// `for` loops over `range` and lists run natively: empty, negative and
// big-int ranges, a zero step, the loop variable after the loop, `break`
// with `else`, lists that the body changes, a list subclass that
// overrides `__iter__` and when the loop lets go of its iterable. The
// program ends with an uncaught error from a native loop, after caught ones
// whose tracebacks it prints, so this compares the whole stdout and stderr.
// 3.11 runs nothing natively.
fn loops_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/loops.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 25 of its 25 units run from source in the embedded CPython interpreter"
    } else {
        "so 3 of its 25 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// Native bodies append to lists, index them, read and write dicts and
// take their lengths, with exact lists and dicts, with subclasses that
// override those methods, and with keys whose hashing and comparison run
// Python code. They also take and return iterators that containers hold. The
// program prints results and caught tracebacks, so this compares the whole
// stdout and stderr. 3.11 runs nothing natively.
fn collections_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/exact_collections.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 33 of its 33 units run from source in the embedded CPython interpreter"
    } else {
        "so 9 of its 33 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// Native bodies assign to several targets: swaps, tuples, lists, iterators
// with side effects, starred and nested targets, and loop targets. The
// program prints the order of evaluation, stores and drops, the identity of
// the stored objects and caught tracebacks, and ends with an uncaught error,
// so this compares the whole stdout and stderr. 3.11 runs nothing natively.
fn unpacking_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/unpacking.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 71 of its 71 units run from source in the embedded CPython interpreter"
    } else {
        "so 7 of its 71 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// Native functions drop their variables in the order that `CPython` does as
// they return, which differs between releases.
fn drop_order_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/drop_order.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 14 of its 14 units run from source in the embedded CPython interpreter"
    } else {
        "so 1 of its 14 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// A variable that a handler rebinds drops its old value at once, though the
// traceback held that too.
fn drops_in_handlers_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/drop_in_handlers.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 15 of its 15 units run from source in the embedded CPython interpreter"
    } else {
        "so 2 of its 15 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

fn same_output(dir: &Path, binary: &Path, program: &Program, python: &str) {
    let native = support::run_within(&mut Command::new(binary), DEADLINE)
        .unwrap_or_else(|stderr| panic!("{stderr}"));
    let cpython = support::run_within(
        support::cpython(python)
            .current_dir(dir)
            .arg(program.entry()),
        DEADLINE,
    )
    .unwrap_or_else(|stderr| panic!("{stderr}"));
    assert_eq!(native.status.code(), cpython.status.code(), "{python}");
    for (native, cpython) in [
        (&native.stdout, &cpython.stdout),
        (&native.stderr, &cpython.stderr),
    ] {
        assert_eq!(
            files(&String::from_utf8_lossy(native), program.entry()),
            files(&String::from_utf8_lossy(cpython), program.entry()),
            "{python}"
        );
    }
}

// `traceback` with each entry's file named by its file name alone. The
// binary runs its entry module from where it unpacks, as `__main__.py`,
// so that name stands for `entry`.
fn files(traceback: &str, entry: &str) -> String {
    traceback
        .lines()
        .map(|line| {
            // The traceback of a group indents its entries behind a bar.
            let start = line.trim_start_matches([' ', '|']);
            let Some(rest) = start.strip_prefix("File \"") else {
                return line.to_owned();
            };
            let margin = &line[..line.len() - start.len()];
            let (path, rest) = rest.split_once('"').unwrap();
            let name = path.rsplit(['/', '\\']).next().unwrap();
            let name = if name == "__main__.py" { entry } else { name };
            format!("{margin}File \"{name}\"{rest}")
        })
        .collect::<Vec<_>>()
        .join("\n")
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
        warning.contains("so all 3 of its 3 units run from source in the embedded CPython"),
        "{warning}"
    );
}

// A marked function that needs the interpreter fails the build, and one that
// compiles runs natively. Where every function runs from source, the build
// warns instead. A misplaced marker fails every build.
fn native_markers_require_native_code(python: &str) {
    let dir = support::test_dir();
    let source = indoc! {"
        from ferropy import native


        @native
        def typed(x: int) -> int:
            return x + 1


        @native
        def untyped(x):
            return x


        print(typed(1), untyped(2))
    "};
    let result = try_build_with(&dir, Program::from(source), python, &[], &[]);
    if python == "3.11" || python.ends_with('t') {
        let (_, warning) = result.unwrap_or_else(|error| panic!("{python}: {error}"));
        assert!(
            warning.contains("warning: 2 functions that `@ferropy.native` marks run from source"),
            "{python}: {warning}"
        );
    } else {
        let error = result.unwrap_err();
        assert!(
            error.contains(
                "error[native-marker]: `untyped` is marked native but needs the interpreter"
            ),
            "{python}: {error}"
        );
        assert!(!error.contains("`typed` is marked"), "{python}: {error}");
        let program = Program::from(source);
        let check = support::ferropy(&dir)
            .env_remove("VIRTUAL_ENV")
            .env_remove("CONDA_PREFIX")
            .args(["check", "--python-version", python, program.entry()])
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&check.stdout).into_owned()
            + &String::from_utf8_lossy(&check.stderr);
        assert!(!check.status.success(), "{python}: {report}");
        assert!(
            report.contains("`untyped` is marked native but needs the interpreter"),
            "{python}: {report}"
        );
    }

    let source = indoc! {"
        from ferropy import native


        @native
        class Shape:
            pass


        print(Shape())
    "};
    for backend in ["auto", "source"] {
        let error = try_build_with(
            &dir,
            Program::from(source),
            python,
            &["--backend", backend],
            &[],
        )
        .unwrap_err();
        assert!(
            error.contains("native marker on a class is not supported"),
            "{python}, {backend}: {error}"
        );
    }
}

// Decorators run from source, and the functions they decorate run
// natively, so a wrapper that calls one reaches native code. A function
// under an unproven decorator runs natively too. The fixture covers
// `functools` caches, untyped decorators that return or replace their
// function, stacked and parenthesized decorators, methods, properties, and
// tracebacks through wrappers, and ends with an uncaught error from a native
// function under `functools.wraps`, so this compares the whole stdout and
// stderr. 3.11 runs everything from source.
fn decorators_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/decorated_mixed.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 72 of its 72 units run from source in the embedded CPython interpreter"
    } else {
        "so 27 of its 72 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// Generic functions and methods of generic classes run natively and read
// their type parameters from their closure, whose cells the program also
// changes and empties. 3.12 introduced type parameters.
fn generics_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/generic_mixed.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = "so 6 of its 33 units run from source in the embedded CPython interpreter";
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// Native code of a mixed program also runs what ty wrongly finds unreachable.
// 3.11 runs everything from source.
fn type_variable_tests_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/type_variable_tests_rejected.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 13 of its 13 units run from source in the embedded CPython interpreter"
    } else {
        "so 2 of its 13 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// The interpreter runs an operator whose operand has a type that hides which
// method comes first.
fn hidden_operator_methods_like_cpython(python: &str) {
    for source in [
        include_str!("../fixtures/operands_that_hide_methods.py"),
        include_str!("../fixtures/operand_of_the_same_hidden_class.py"),
        include_str!("../fixtures/exceptions_that_hide_methods.py"),
        include_str!("../fixtures/iterators_that_hide_methods.py"),
        include_str!("../fixtures/managers_that_hide_methods.py"),
    ] {
        let dir = support::test_dir();
        let program = Program::from(source);
        let (binary, _) = build(&dir, &program, python);
        same_output(&dir, &binary, &program, python);
    }
}

// `except*` clauses run natively: they split groups, wrap exceptions that are
// not groups, and raise together what they raised and what none matched. The
// program ends with an uncaught group, so this compares the whole stdout and
// stderr. 3.11 runs everything from source.
fn except_star_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/except_star_mixed.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 40 of its 40 units run from source in the embedded CPython interpreter"
    } else {
        "so 8 of its 40 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// Numbers that native code computes or counts keep one identity however
// often they leave native code: computed and aliased ints and floats, loop
// variables, a value that escapes and is then returned, and one passed to
// another function. 3.11 runs nothing natively.
fn identity_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/identity.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 36 of its 36 units run from source in the embedded CPython interpreter"
    } else {
        "so 4 of its 36 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// `load` tests a global that it rebinds, which only the interpreter runs.
fn global_lifetime_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/global_lifetime.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 4 of its 4 units run from source"
    } else {
        "so 2 of its 4 units run from source"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

fn recursive_errors_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/recursion_errors.py"));
    let (binary, warning) = build(&dir, &program, python);
    // Only module initialization runs from source when watchers are available.
    let expected_units = if python == "3.11" || python.ends_with('t') {
        "so all 5 of its 5 units run from source"
    } else {
        "so 1 of its 5 units run from source"
    };
    assert!(warning.contains(expected_units), "{warning}");
    let native = run_binary(&dir, &binary);
    let expected = support::stdout(
        support::cpython(python)
            .current_dir(&dir)
            .arg(program.entry()),
    );
    assert_eq!(native, expected, "{python}");
    let output = support::ferropy(&dir)
        .args([
            "build",
            "--backend",
            "source",
            "--python-version",
            python,
            program.entry(),
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(run_binary(&dir, &binary), expected, "{python}");
}

fn run_binary(dir: &Path, binary: &Path) -> String {
    support::stdout(
        Command::new(binary)
            .current_dir(dir)
            .env("FERROPY_CACHE_DIR", support::cache()),
    )
}

// Lists of numbers that native functions build in locals hold their items
// natively until the list leaves native code: appended, indexed, stored,
// measured and looped over, changed while a loop runs, rebound, passed to
// functions that change them, aliased and printed. Items keep one identity
// however they leave. The program prints results and caught tracebacks, so
// this compares the whole stdout and stderr. 3.11 runs nothing natively.
fn native_lists_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/hybrid_lists.py"));
    let (binary, warning) = build(&dir, &program, python);
    let expected = if python == "3.11" {
        "so all 87 of its 87 units run from source in the embedded CPython interpreter"
    } else {
        "so 6 of its 87 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
}

// The strict tests of these programs cover the runtime's own values. Here the
// same operations work on the interpreter's objects.
fn exhaustive_cases_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("exhaustive", "mixed.py");
    let (binary, _) = build(&dir, &program, python);
    let native = support::run_within(Command::new(&binary).env("PYTHONUTF8", "1"), DEADLINE)
        .unwrap_or_else(|stderr| panic!("{stderr}"));
    let cpython = support::run_within(
        support::cpython(python)
            .current_dir(&dir)
            .env("PYTHONUTF8", "1")
            .arg(program.entry()),
        DEADLINE,
    )
    .unwrap_or_else(|stderr| panic!("{stderr}"));
    let sources = String::from_utf8(native.stderr).unwrap();
    assert!(
        native.status.success() && cpython.status.success(),
        "{python}: {sources}"
    );
    let [native, cpython] =
        [native.stdout, cpython.stdout].map(|stdout| String::from_utf8(stdout).unwrap());
    assert!(
        native == cpython,
        "{python}\n{}",
        support::first_differences(&native, &cpython)
    );
    // 3.11 has no function watchers, so nothing runs natively there.
    if python == "3.11" {
        return;
    }
    // The program reports the functions whose source ran, as
    // `module.function`, with those of the standard library. The programs for
    // `math` compare the runtime's own implementation, but this build calls
    // the interpreter's.
    let modules: Vec<_> = program
        .modules()
        .map(|(path, _)| path.trim_end_matches(".py"))
        .filter(|module| !["mixed", "math_close", "math_exact"].contains(module))
        .collect();
    let (tops, functions): (Vec<_>, Vec<_>) = sources
        .split_whitespace()
        .filter_map(|name| name.split_once('.'))
        .filter(|(module, _)| modules.contains(module))
        .partition(|(_, function)| *function == "<module>");
    for module in modules {
        assert!(
            tops.contains(&(module, "<module>")),
            "import `{module}` in tests/fixtures/exhaustive/mixed.py"
        );
    }
    assert_eq!(
        functions,
        [
            ("bytes_methods", "sequences"),
            ("sequences", "delete"),
            ("sequences", "delete_range"),
            ("sequences", "delete_slice"),
            ("show", "show"),
            ("str_methods", "strings"),
        ],
        "{python}: the source of other operations ran, so the comparison says nothing about \
         native code; write each operation as a function that takes its operands, with no \
         lambda, comprehension or other construct that `ferropy check` reports"
    );
}

// The library writes the sources that a build compiles, which the
// benchmarks include. 3.11 has no function watchers, so nothing runs
// natively there. The cpython unit tests snapshot the emitted code; the
// references and sites hold bytecode and line tables of each release, so
// this checks only that each file is written where `main.rs` includes it.
fn emits_native_sources(python: &str) {
    let dir = support::test_dir();
    let cpython = support::cpython(python);
    assert_eq!(
        cpython.get_args().len(),
        0,
        "emit_mixed takes an interpreter, not a launcher and its arguments"
    );
    let interpreter = Path::new(cpython.get_program());
    let release = python.parse().unwrap();

    let missing = dir.join("missing.py");
    fs::write(&missing, "import test\n").unwrap();
    let error = build::emit_mixed(
        SystemPath::from_std_path(&missing).unwrap(),
        release,
        interpreter,
        &dir.join("missing"),
    )
    .unwrap_err();
    // The report names the program's temporary path.
    assert!(
        error
            .downcast_ref::<Rejection>()
            .unwrap()
            .to_string()
            .contains("importing `test` in a program that runs in the embedded interpreter"),
        "{error}"
    );

    let entry = dir.join("program.py");
    fs::write(
        &entry,
        indoc! {"
            def add(a: int, b: int) -> int:
                return a + b


            def untyped(x):
                return x
        "},
    )
    .unwrap();
    let native = dir.join("native");
    let emitted = build::emit_mixed(
        SystemPath::from_std_path(&entry).unwrap(),
        release,
        interpreter,
        &native,
    );
    if python == "3.11" {
        assert!(emitted.is_err());
        return;
    }
    emitted.unwrap();
    let code = fs::read_to_string(native.join("main.rs")).unwrap();
    assert!(code.contains("include_bytes!(\"references/0\")"), "{code}");
    assert!(fs::metadata(native.join("references/0")).unwrap().len() > 0);
    let sites = fs::read_to_string(native.join("sites/0")).unwrap();
    assert!(sites.starts_with("[Site {"), "{sites}");
}

// The build compiles the program's modules that only `--include` or a doctest
// example names with those that its import statements reach, so their typed
// functions run natively too. The includes name a package's module, whose
// package and siblings come with it, modules the program also imports, one it
// never imports and one that CPython cannot compile. 3.11 runs nothing
// natively.
fn includes_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("included", "app.py");
    let includes = ["plugins.first", "shared", "app", "never", "uncompilable"];
    let args = includes.map(|name| ["--include", name]).concat();
    let (binary, warning) = try_build_with(&dir, program.clone(), python, &[], &args)
        .unwrap_or_else(|error| panic!("{error}"));
    let expected = if python == "3.11" {
        "so all 33 of its 33 units run from source in the embedded CPython interpreter"
    } else {
        "so 16 of its 33 units run from source in the embedded CPython interpreter"
    };
    assert!(warning.contains(expected), "{warning}");
    same_output(&dir, &binary, &program, python);
    // A native function has no frame, which shows that these run natively.
    let output = support::run_within(
        Command::new(&binary).args(["plugins.first", "plugins", "shared", "examples"]),
        DEADLINE,
    )
    .unwrap_or_else(|stderr| panic!("{stderr}"));
    let stdout = support::Outcome::of(&output).stdout;
    let caller = if python == "3.11" {
        "caller"
    } else {
        "<module>"
    };
    assert_eq!(stdout.matches(caller).count(), 4, "{python}: {stdout}");
}

// `check` names each unit that a build with the same includes runs from
// source, which the build's warning counts, and the warning suggests that
// command.
fn checks_includes_as_the_build(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("included", "app.py");
    let args = ["--include", "plugins.first", "--include", "uncompilable"];
    let (_, warning) = try_build_with(&dir, program.clone(), python, &[], &args)
        .unwrap_or_else(|error| panic!("{error}"));
    let command = format!(
        "`ferropy check --python-version {python} {} app.py`",
        args.join(" ")
    );
    assert!(warning.contains(&command), "{warning}");
    let output = support::ferropy(&dir)
        .env_remove("VIRTUAL_ENV")
        .env_remove("CONDA_PREFIX")
        .args(["check", "--python-version", python])
        .args(["--output-format", "concise"])
        .args(args)
        .arg(program.entry())
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{report}");
    let source = report.matches(" needs the interpreter: ").count();
    assert!(
        warning.contains(&format!(" {source} of its ")),
        "{warning}\n{report}"
    );
    // Only the build's interpreter knows that it cannot compile the module.
    let reason = if python == "3.11" {
        "`unused` needs the interpreter: a function on Python 3.11"
    } else {
        "`unused` needs the interpreter: a module that CPython cannot compile"
    };
    assert!(report.contains(reason), "{report}");
}

fn boolean_boundaries_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/boolean_boundaries.py"));
    let (binary, _) = build(&dir, &program, python);
    same_output(&dir, &binary, &program, python);
}

fn mutable_projections_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/stale_mutable_projections.py"));
    let (binary, _) = build(&dir, &program, python);
    same_output(&dir, &binary, &program, python);
}

fn self_unions_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/self_unions.py"));
    let (binary, _) = build(&dir, &program, python);
    same_output(&dir, &binary, &program, python);
}

// ty gives these attributes and items a type that they no longer have, which
// the strict gate rejects.
fn stale_attributes_like_cpython(python: &str) {
    let dir = support::test_dir();
    for source in [
        include_str!("../fixtures/stale_attributes.py"),
        include_str!("../fixtures/stale_callables.py"),
    ] {
        let program = Program::from(source);
        let (binary, _) = build(&dir, &program, python);
        same_output(&dir, &binary, &program, python);
    }
}

// Functions that compile use attributes and values of type `Any` of the
// interpreter's objects, which the rejected function makes the program use.
fn dynamic_attributes_like_cpython(python: &str) {
    let dir = support::test_dir();
    let main = indoc! {"
        import any_values
        import get_attributes
        import set_attributes
        import workers


        def untyped(value):
            return value


        print(untyped(1))
    "};
    let program = Program::from([
        ("input.py", main),
        ("any_values.py", include_str!("../fixtures/any_values.py")),
        (
            "get_attributes.py",
            include_str!("../fixtures/get_attributes.py"),
        ),
        (
            "set_attributes.py",
            include_str!("../fixtures/set_attributes.py"),
        ),
        // The `try` takes the error for an attribute that only the class from
        // outside the program defines.
        (
            "workers.py",
            indoc! {"
                import threading


                class Worker(threading.Thread):
                    def stop(self) -> None:
                        try:
                            self.join()
                        except RuntimeError:
                            print('not started')


                Worker().stop()
            "},
        ),
    ]);
    let (binary, _) = build(&dir, &program, python);
    same_output(&dir, &binary, &program, python);
}

// Lists that an object updates through its reflected method, which the strict
// gate rejects where ty gives the list another type.
fn reflected_list_updates_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/list_reflected_add_rejected.py"));
    let (binary, _) = build(&dir, &program, python);
    same_output(&dir, &binary, &program, python);
}

// Code that reaches a rejected definition through an alias, a re-export or a
// module follows the definition.
fn rejected_definitions_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("rejected_aliases", "program.py");
    let (binary, _) = build(&dir, &program, python);
    same_output(&dir, &binary, &program, python);
}

// The strict gate rejects a class in a function, which native code would share
// between the calls.
fn local_classes_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/local_classes_rejected.py"));
    let (binary, _) = build(&dir, &program, python);
    same_output(&dir, &binary, &program, python);
}

// Native and interpreted code give each other functions of `math`.
fn math_functions_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/math_values_rejected.py"));
    let (binary, _) = build(&dir, &program, python);
    same_output(&dir, &binary, &program, python);
}

// A function that unpacks in a comprehension falls back to the interpreter,
// which runs the four forms as CPython does.
fn unpacking_in_comprehensions_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(include_str!("../fixtures/comprehension_unpacking.py"));
    let (binary, _) = build(&dir, &program, python);
    same_output(&dir, &binary, &program, python);
}
