mod support;

use std::{fs, process::Command};

use indoc::indoc;

// A program's modules by path. The first one is the entry file.
type Files<'a> = [(&'a str, &'a str)];

// Report the diagnostics of a rejected program. `check` and a rejected build
// print the same report and write no files. Should a build get past the gate,
// it stays offline and builds into the tests' target directory.
fn rejection(files: &Files, args: &[&str]) -> String {
    let dir = support::tempdir();
    for (path, source) in files {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let entries = || {
        let mut entries: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        entries.sort();
        entries
    };
    let written = entries();
    let [check, build] = ["check", "build"].map(|command| {
        let output = support::ferropy(dir.path())
            .arg(command)
            .args(args)
            .arg(files[0].0)
            .output()
            .unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{command}: {error}");
        // An internal error also exits with status 1, but reports no rejection.
        assert!(!error.contains("internal error"), "{command}: {error}");
        assert!(output.stdout.is_empty(), "{command}: {files:?}");
        assert_eq!(entries(), written, "{command} wrote files");
        error
    });
    assert_eq!(check, build);
    check
}

fn report(source: &str) -> String {
    report_program(&[("input.py", source)])
}

// The concise errors, without the fallback notes.
fn report_program(files: &Files) -> String {
    concise(files)
        .lines()
        .filter(|line| !line.contains(" info[fallback] "))
        .flat_map(|line| [line, "\n"])
        .collect()
}

fn concise(files: &Files) -> String {
    rejection(files, &["--output-format", "concise"])
}

// The fallback notes, without the errors.
fn fallback(files: &Files) -> Vec<String> {
    concise(files)
        .lines()
        .filter_map(|line| line.split_once(" info[fallback] "))
        .map(|(position, message)| format!("{position} {message}"))
        .collect()
}

// Reported positions and codes, without the messages.
fn positions(errors: &str) -> Vec<&str> {
    errors
        .lines()
        .filter_map(|line| line.split_once(" error[").map(|(position, _)| position))
        .collect()
}

fn full_report(source: &str) -> String {
    rejection(&[("input.py", source)], &[])
}

#[test]
fn all_ty_errors() {
    let errors = report(indoc! {"
        def double(n: int) -> int:
            return n * 2

        print(1)
        x = double('a')
        y = double('b')
    "});
    assert_eq!(
        positions(&errors),
        ["input.py:5:12:", "input.py:6:12:"],
        "{errors}"
    );
    assert!(
        errors.contains("error[invalid-argument-type] Argument to function `double` is incorrect: Expected `int`, found `Literal[\"a\"]`"),
        "{errors}"
    );
    assert!(
        report(include_str!("fixtures/type_error.py"))
            .contains("input.py:5:17: error[invalid-argument-type]")
    );
}

#[test]
fn full_format_shows_code_frames() {
    let errors = full_report(indoc! {r#"
        def double(n: int) -> int:
            return n * 2


        print(double("a"))
    "#});
    insta::assert_snapshot!("full", errors);
}

const MIXED: &str = include_str!("fixtures/mixed.py");

#[test]
fn mixed_reports_each_error_once() {
    let errors = report(MIXED);
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:1:8: error[unsupported-syntax] importing `json` from outside the source root is not supported yet",
            "input.py:4:25: error[unsupported-type] `set[float]` has type set[float]",
            "input.py:11:5: error[missing-annotation] unannotated return for `untyped`",
            "input.py:11:13: error[missing-annotation] unannotated parameter `x`",
            "input.py:15:10: error[dynamic-type] `json.loads(\"{}\")` has type Any",
        ],
        "{errors}"
    );
}

#[test]
fn unsupported_constructs_in_source_order() {
    let errors = report(indoc! {r#"
        ys = [v * 2 for v in [1, 2]]
        g = lambda v: v
        print(f"{1:>3}", end="")
        s = {1, 2}
        class P:
            pass
        n = 2 ** 3
        print('abc'[1:])
        t = 1 if ys else 2
    "#});
    let messages = errors
        .lines()
        .map(|line| line.split_once("] ").unwrap().1)
        .collect::<Vec<_>>();
    assert_eq!(
        messages,
        [
            "list comprehension is not supported yet",
            "lambda is not supported yet",
            "keyword argument is not supported yet",
            "set display is not supported yet",
            "class definition is not supported yet",
            "`**` operator is not supported",
            "slicing is not supported yet",
            "conditional expression is not supported yet",
        ],
        "{errors}"
    );
}

#[test]
fn emitter_rejections_report_in_one_run() {
    let errors = report(indoc! {r#"
        def f() -> int:
            return n

        n = 1
        for c in 'ab':
            print(c)
        xs = [1, 2]
        print([1] < [2])
        a, b = "ab"
        xs.sort()
        y = print(1)
        while True:
            m = 1
            break
        print(m)
    "#});
    assert_eq!(
        positions(&errors),
        [
            "input.py:5:10:",
            "input.py:8:7:",
            "input.py:9:8:",
            "input.py:10:1:",
            "input.py:11:5:",
            "input.py:15:7:",
        ],
        "{errors}"
    );
    for code in ["unsupported-operation", "possibly-unbound"] {
        assert!(errors.contains(&format!("error[{code}]")), "{errors}");
    }
    assert!(!errors.contains("internal error"), "{errors}");
}

#[test]
fn rejected_statements_poison_their_names() {
    let errors = report(indoc! {"
        a, b = 'ab'
        print(a)
        print(b)
    "});
    assert_eq!(positions(&errors), ["input.py:1:8:"], "{errors}");
}

#[test]
fn unused_function_reports_annotations_not_reads() {
    let errors = report(indoc! {"
        print(1)
        def unused(x):
            print(x)
            return x
    "});
    assert_eq!(
        positions(&errors),
        ["input.py:2:5:", "input.py:2:12:"],
        "{errors}"
    );
}

#[test]
fn dynamic_union() {
    let errors = report(include_str!("fixtures/dynamic_union.py"));
    assert!(
        errors.contains("4:21: error[dynamic-type] `int | Any` has type int | Any"),
        "{errors}"
    );
    assert!(!errors.contains("`value`"), "{errors}");
}

#[test]
fn combines_ty_and_mapping_errors() {
    let errors = report(indoc! {"
        print(missing)
        def f(x):
            return x
        values: frozenset[int] = frozenset()
    "});
    for code in [
        "unresolved-reference",
        "missing-annotation",
        "unsupported-type",
    ] {
        assert!(errors.contains(code), "{errors}");
    }
    // ty's unresolved name is not also reported as dynamic.
    assert!(!errors.contains("dynamic-type"), "{errors}");
}

#[test]
fn stable_mixed_report() {
    let errors = report(MIXED);
    assert_eq!(errors, report(MIXED));
    insta::assert_snapshot!("mixed", errors);
}

#[test]
fn unicode_columns_and_multiline_expressions() {
    let errors = report("é = 1; print(missing)\n");
    assert_eq!(positions(&errors), ["input.py:1:14:"], "{errors}");
    let errors = report("x = frozenset(\n [1, 2]\n)\n");
    assert_eq!(errors.lines().count(), 1, "{errors}");
    assert!(errors.contains(r"`frozenset(\n [1, 2]\n)`"), "{errors}");
}

#[test]
fn syntax_errors_skip_type_inference() {
    let errors = report("x = )\ny = )\n");
    for line in [1, 2] {
        assert!(
            errors.contains(&format!("input.py:{line}:5: error[invalid-syntax]")),
            "{errors}"
        );
    }
    assert!(
        errors
            .lines()
            .all(|line| line.contains("error[invalid-syntax]")),
        "{errors}"
    );
}

#[test]
fn inspection_still_accepts_mixed_types() {
    let output = Command::new(env!("CARGO_BIN_EXE_ferropy"))
        .args(["check", "--dump-types", "tests/fixtures/mixed.py"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stderr, b"");
    let dump = String::from_utf8(output.stdout).unwrap();
    assert_eq!(dump.matches("Err(Dynamic)").count(), 4);
}

#[test]
fn checks_builtin_value_contexts() {
    let errors = report(indoc! {"
        def f(x):
            for i in range(x):
                print(x)
        y = abs(len(range(2)))
        z = range(2)
    "});
    // Reads of the unannotated parameter repeat its missing annotation.
    assert!(!errors.contains("dynamic-type"), "{errors}");
    // Only `for` headers consume a range without a value type.
    assert_eq!(
        errors.matches("error[unsupported-type] `range(2)`").count(),
        2,
        "{errors}"
    );
}

#[test]
fn unpacking_target_inherits_value_error() {
    let errors = report(indoc! {"
        def f(x):
            a, b = x
            return a
    "});
    assert_eq!(
        positions(&errors),
        ["input.py:1:5:", "input.py:1:7:"],
        "{errors}"
    );
}

#[test]
fn dynamic_annotations_report_once() {
    let errors = report(indoc! {"
        from typing import Any
        def f(x: Any | int) -> int:
            if x:
                print(x)
            return 1
        def g(y) -> int:
            if y:
                print(y)
            return 2
    "});
    assert_eq!(
        positions(&errors),
        ["input.py:2:10:", "input.py:6:7:"],
        "{errors}"
    );
}

#[test]
fn comprehension_reported_as_construct() {
    let errors = report(indoc! {"
        def f(n: int) -> set[int]:
            return {i for i in range(n) if n}
    "});
    assert!(
        errors.contains("2:12: error[unsupported-syntax] set comprehension is not supported yet"),
        "{errors}"
    );
    assert!(!errors.contains("range(n)"), "{errors}");
}

#[test]
fn union_operands_need_narrowing() {
    let errors = report(indoc! {"
        def size(x: str | list[int]) -> int:
            return len(x)

        def show(x: str | list[str]) -> None:
            print(x[0])

        def has(xs: list[str] | str) -> bool:
            return 'a' in xs

        print(size('ab'), has('a'), isinstance(1, type(None)))
        show('a')
    "});
    for expected in [
        "2:16: error[unsupported-union] `x` has union type str | list[int] where it needs one type",
        "5:11: error[unsupported-union] `x` has union type str | list[str] where it needs one type",
        "8:19: error[unsupported-union] `xs` has union type list[str] | str where it needs one type",
        "10:43: error[unsupported-class] `type(None)` is not a builtin class that isinstance supports",
    ] {
        assert!(errors.contains(expected), "{errors}");
    }
}

#[test]
fn cascades_report_their_cause_once() {
    for (source, expected) in [
        // An unsupported annotation covers reads of its target.
        (
            "from typing import Any\nx: Any = 1\nprint(x)\n",
            &["input.py:2:4:"][..],
        ),
        // One report covers an attribute chain.
        (
            "import os.path\nprint(os.path.sep)\n",
            &["input.py:1:8:", "input.py:2:7:"],
        ),
        // ty's error at an iterable covers the loop targets.
        (
            "xs = [1, 2]\nfor i, (a, b) in xs:\n    print(i)\n",
            &["input.py:2:5:", "input.py:2:18:"],
        ),
        (
            "for [a] in range(3):\n    print(a)\n",
            &["input.py:1:5:", "input.py:1:12:"],
        ),
    ] {
        let errors = report(source);
        assert_eq!(positions(&errors), expected, "{errors}");
    }
}

#[test]
fn rejected_branch_assignments_stay_possibly_unbound() {
    let errors = report(indoc! {"
        xs = [1]
        if xs:
            y = [1] < [2]
        print(y)
    "});
    assert_eq!(
        positions(&errors),
        ["input.py:3:9:", "input.py:4:7:"],
        "{errors}"
    );
    assert!(errors.contains("error[possibly-unbound]"), "{errors}");
}

#[test]
fn warnings_do_not_reject() {
    let dir = support::tempdir();
    fs::write(
        dir.path().join("input.py"),
        "x = 1  # ty: ignore[invalid-assignment]\nprint(x)\n",
    )
    .unwrap();
    let output = support::ferropy(dir.path())
        .args(["check", "input.py"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

#[test]
fn rejected_names_do_not_hide_other_rejections() {
    // A rejection in one branch does not poison a sibling branch.
    let errors = report(indoc! {r#"
        def f(c: bool, n: int) -> int:
            x = 1
            if c:
                x = "a" * n
            else:
                print("b" * x)
            return 1


        print(f(True, 1))
    "#});
    assert_eq!(
        positions(&errors),
        ["input.py:4:13:", "input.py:6:15:"],
        "{errors}"
    );
    // A read of a rejected name goes on to the statement's other rejections.
    let errors = report(indoc! {r#"
        def f(n: int) -> int:
            x = "a" * n
            return len(x) + ([1] < [2])


        print(f(1))
    "#});
    assert_eq!(
        positions(&errors),
        ["input.py:2:9:", "input.py:3:22:"],
        "{errors}"
    );
}

#[test]
fn statement_reports_cover_their_headers() {
    let errors = report(indoc! {"
        import functools


        @functools.cache
        def f() -> int:
            return 1


        class A(metaclass=type):
            pass
    "});
    assert_eq!(
        positions(&errors),
        ["input.py:1:8:", "input.py:5:5:", "input.py:9:7:"],
        "{errors}"
    );
}

#[test]
fn list_repetition_is_planned_on_either_side() {
    let errors = report("xs = 3 * [0]\nprint(xs)\n");
    assert!(errors.contains("is not supported yet"), "{errors}");
}

#[test]
fn emitter_rejections_report_with_type_errors() {
    let errors = report(indoc! {r#"
        def wrong() -> int:
            return "a"


        def compare(xs: list[int]) -> bool:
            return xs < xs


        values = frozenset([1])
        print("a" * len([1]))
    "#});
    assert_eq!(
        errors.lines().collect::<Vec<_>>(),
        [
            "input.py:2:12: error[invalid-explicit-return] Return type does not match returned value: expected `int`, found `Literal[\"a\"]`",
            "input.py:6:12: error[unsupported-operation] comparing `list[int]` with `list[int]` using `<` is not supported yet",
            "input.py:9:10: error[unsupported-type] `frozenset([1])` has type frozenset[int]",
            "input.py:10:7: error[unsupported-operation] `*` between `Literal[\"a\"]` and `int` is not supported",
        ],
        "{errors}"
    );
}

#[test]
fn rejected_statements_report_once() {
    let errors = report(indoc! {"
        pair = frozenset([1, 2])
        a, b = pair
        print(a, b, [1] < [2])
    "});
    assert_eq!(
        positions(&errors),
        ["input.py:1:8:", "input.py:3:13:"],
        "{errors}"
    );
}

#[test]
fn emitter_rejections_report_across_modules() {
    let errors = report_program(&[
        (
            "input.py",
            indoc! {"
                import util

                print(len(util.ITEMS))
                print([1] < [2])
            "},
        ),
        (
            "util.py",
            indoc! {"
                ITEMS = frozenset([1])
                print('a' * len([1]))
            "},
        ),
    ]);
    assert_eq!(
        positions(&errors),
        ["input.py:4:7:", "util.py:1:9:", "util.py:2:7:"],
        "{errors}"
    );
}

#[test]
fn rejected_signatures_keep_emitter_rejections() {
    let errors = report_program(&[(
        "input.py",
        indoc! {"
            def f(x: int = len('a')) -> int:
                return x


            print(f())
            print([1] < [2])
        "},
    )]);
    assert_eq!(
        positions(&errors),
        ["input.py:1:16:", "input.py:6:7:"],
        "{errors}"
    );
}

#[test]
fn duplicate_functions_keep_the_first_signature() {
    let errors = report_program(&[(
        "input.py",
        indoc! {"
            def f(a: int, b: int) -> int:
                return a


            def f(a: int) -> int:
                print([1] < [2])
                return a


            print(f(1))
        "},
    )]);
    assert_eq!(
        positions(&errors),
        ["input.py:5:5:", "input.py:6:11:"],
        "{errors}"
    );
}

#[test]
fn rejected_signatures_keep_rejections_in_their_bodies() {
    let errors = report_program(&[(
        "input.py",
        indoc! {"
            def f(x):
                print([1] < [2])
                return x
        "},
    )]);
    assert_eq!(
        positions(&errors),
        ["input.py:1:5:", "input.py:1:7:", "input.py:2:11:"],
        "{errors}"
    );
}

#[test]
fn compound_headers_report_with_their_bodies() {
    let errors = report(indoc! {"
        if [1] < [2]:
            items = frozenset([1])
    "});
    assert_eq!(
        positions(&errors),
        ["input.py:1:4:", "input.py:2:13:"],
        "{errors}"
    );
}

#[test]
fn fallback_spreads_to_callers_and_uses() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            def rejected(x):
                return x


            def caller() -> None:
                rejected(1)


            def user() -> None:
                f = rejected


            def native() -> int:
                return 1


            def chained() -> None:
                caller()


            print(native())
            chained()
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:5: `rejected` needs the interpreter: it has an error",
            "input.py:5:5: `caller` needs the interpreter: it calls `rejected`, which needs the interpreter",
            "input.py:9:5: `user` needs the interpreter: it uses `rejected`, which needs the interpreter",
            "input.py:17:5: `chained` needs the interpreter: it calls `caller`, which needs the interpreter",
            "input.py:22:1: the top level of `__main__` needs the interpreter: it calls `chained`, which needs the interpreter",
        ]
    );
}

#[test]
fn fallback_spreads_across_modules() {
    let notes = fallback(&[
        (
            "input.py",
            indoc! {"
                import util
                from util import wrapper


                def main() -> None:
                    print(util.helper())


                print(wrapper())
            "},
        ),
        (
            "util.py",
            indoc! {"
                def helper() -> int:
                    items = {1}
                    return 1


                def wrapper() -> int:
                    return helper()
            "},
        ),
    ]);
    assert_eq!(
        notes,
        [
            "input.py:2:18: the top level of `__main__` needs the interpreter: it uses `wrapper`, which needs the interpreter",
            "input.py:5:5: `main` needs the interpreter: it calls `util.helper`, which needs the interpreter",
            "util.py:1:5: `helper` needs the interpreter: it has an error",
            "util.py:6:5: `wrapper` needs the interpreter: it calls `helper`, which needs the interpreter",
        ]
    );
}

#[test]
fn fallback_spreads_to_readers_of_rejected_globals() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            a, b = 'ab'


            def reader() -> str:
                return a


            def shadow() -> str:
                a = 'c'
                return a


            def param(b: str) -> str:
                return b


            print(shadow(), param('d'))
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:8: the top level of `__main__` needs the interpreter: it has an error",
            "input.py:4:5: `reader` needs the interpreter: it reads `a`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn fallback_covers_emitter_rejections() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            def compare() -> bool:
                return [1] < [2]


            print(compare())
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:5: `compare` needs the interpreter: it has an error",
            "input.py:5:7: the top level of `__main__` needs the interpreter: it calls `compare`, which needs the interpreter",
        ]
    );
}

#[test]
fn fallback_skips_programs_with_invalid_syntax() {
    let errors = concise(&[("input.py", "def f(x):\n    return x\ny = )\n")]);
    assert!(!errors.contains("info[fallback]"), "{errors}");
}

#[test]
fn full_format_marks_fallback_causes() {
    let errors = full_report(indoc! {"
        def rejected(x):
            return x


        def caller() -> None:
            rejected(1)


        caller()
    "});
    insta::assert_snapshot!("fallback", errors);
}

#[test]
fn fallback_keeps_errors_on_native_calls() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            def items() -> list[int]:
                return [1]


            def user() -> None:
                s = frozenset(items())


            user()
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:5:5: `user` needs the interpreter: it has an error",
            "input.py:9:1: the top level of `__main__` needs the interpreter: it calls `user`, which needs the interpreter",
        ]
    );
}

#[test]
fn fallback_spreads_to_readers_of_fallen_top_levels() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            def rejected() -> int:
                items = {1}
                return 1


            X = rejected()


            def reader() -> int:
                return X
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:5: `rejected` needs the interpreter: it has an error",
            "input.py:6:5: the top level of `__main__` needs the interpreter: it calls `rejected`, which needs the interpreter",
            "input.py:9:5: `reader` needs the interpreter: it reads `X`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn fallback_spreads_to_readers_of_global_rebindings() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            x = 1


            def setter() -> None:
                global x
                x = 2


            def reader() -> int:
                return x
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:1: the top level of `__main__` needs the interpreter: it binds `x`, which code in the interpreter also binds",
            "input.py:4:5: `setter` needs the interpreter: it has an error",
            "input.py:9:5: `reader` needs the interpreter: it reads `x`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn fallback_follows_globals_across_modules() {
    let notes = fallback(&[
        (
            "input.py",
            indoc! {"
                import util
                from util import X


                def imported() -> str:
                    return X


                def attribute() -> str:
                    return util.Y
            "},
        ),
        ("util.py", "X, Y = 'ab'\n"),
    ]);
    assert_eq!(
        notes,
        [
            "input.py:2:18: the top level of `__main__` needs the interpreter: it reads `X`, which code in the interpreter binds",
            "input.py:5:5: `imported` needs the interpreter: it reads `X`, which code in the interpreter binds",
            "input.py:9:5: `attribute` needs the interpreter: it reads `util.Y`, which code in the interpreter binds",
            "util.py:1:8: the top level of `util` needs the interpreter: it has an error",
        ]
    );
}

#[test]
fn fallback_ignores_scopes_that_shadow_rejected_globals() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            a, b = 'ab'


            def assigned() -> str:
                a = 'x'
                return a


            def parameter(a: str) -> str:
                return a


            def reader() -> str:
                return a
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:8: the top level of `__main__` needs the interpreter: it has an error",
            "input.py:13:5: `reader` needs the interpreter: it reads `a`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn fallback_spreads_through_classes_and_decorators() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            class C:
                def m(self) -> int:
                    return 1


            def deco(fn):
                return fn


            @deco
            def decorated() -> int:
                return 1


            def method() -> int:
                return C().m()


            def caller() -> int:
                return decorated()
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:7: the top level of `__main__` needs the interpreter: it has an error",
            "input.py:6:5: `deco` needs the interpreter: it has an error",
            "input.py:11:5: `decorated` needs the interpreter: it has an error",
            "input.py:15:5: `method` needs the interpreter: it calls `C`, which needs the interpreter",
            "input.py:19:5: `caller` needs the interpreter: it calls `decorated`, which needs the interpreter",
        ]
    );
}

#[test]
fn fallback_records_globals_that_nested_functions_declare() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            def outer() -> None:
                def inner() -> None:
                    global x
                    x = 1


            def reader() -> int:
                return x
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:5: `outer` needs the interpreter: it has an error",
            "input.py:7:5: `reader` needs the interpreter: it reads `x`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn fallback_records_names_that_decorators_bind() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            class C:
                pass


            @(d := C)
            def f() -> int:
                return 1


            def reader() -> None:
                print(d)
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:7: the top level of `__main__` needs the interpreter: it has an error",
            "input.py:6:5: `f` needs the interpreter: it has an error",
            "input.py:10:5: `reader` needs the interpreter: it reads `d`, which code in the interpreter binds",
        ]
    );
}

#[test]
fn fallback_spreads_through_star_imports() {
    let notes = fallback(&[
        (
            "input.py",
            indoc! {"
                from util import *


                def reader() -> None:
                    print(X)
            "},
        ),
        ("util.py", "X, Y = 'ab'\n"),
    ]);
    assert_eq!(
        notes,
        [
            "input.py:1:1: the top level of `__main__` needs the interpreter: it has an error",
            "input.py:4:5: `reader` needs the interpreter: it reads `X`, which code in the interpreter binds",
            "util.py:1:8: the top level of `util` needs the interpreter: it has an error",
        ]
    );
}

#[test]
fn fallback_assumes_external_star_imports_bind_every_global() {
    let notes = fallback(&[(
        "input.py",
        indoc! {"
            from math import *


            def area(r: float) -> float:
                return pi * r * r


            def show() -> None:
                print(1)


            def double(n: int) -> int:
                return n * 2
        "},
    )]);
    assert_eq!(
        notes,
        [
            "input.py:1:1: the top level of `__main__` needs the interpreter: it has an error",
            "input.py:4:5: `area` needs the interpreter: it reads `float`, which `from math import *` may bind",
            "input.py:8:5: `show` needs the interpreter: it calls `print`, which `from math import *` may bind",
            "input.py:12:5: `double` needs the interpreter: it reads `int`, which `from math import *` may bind",
        ]
    );
}

#[test]
fn rejected_programs_fall_back_without_internal_errors() {
    let files = [
        (
            "input.py",
            "import util

print(len(util.ITEMS))
",
        ),
        (
            "util.py",
            "ITEMS = frozenset([1])
",
        ),
    ];
    let errors = concise(&files);
    assert!(!errors.contains("internal error"), "{errors}");
    assert_eq!(
        fallback(&files),
        [
            "input.py:3:11: the top level of `__main__` needs the interpreter: it reads `util.ITEMS`, which code in the interpreter binds",
            "util.py:1:9: the top level of `util` needs the interpreter: it has an error",
        ]
    );
}

#[test]
fn fallback_follows_external_star_imports_through_star_imports() {
    let notes = fallback(&[
        (
            "input.py",
            indoc! {"
                from util import *


                def area() -> None:
                    r = pi
                    print(r)
            "},
        ),
        ("util.py", "from math import *\n"),
    ]);
    assert_eq!(
        notes,
        [
            "input.py:1:1: the top level of `__main__` needs the interpreter: it has an error",
            "input.py:4:5: `area` needs the interpreter: it reads `pi`, which code in the interpreter binds",
            "util.py:1:1: the top level of `util` needs the interpreter: it has an error",
        ]
    );
}

#[test]
fn fallback_follows_external_star_imports_through_named_imports() {
    let notes = fallback(&[
        (
            "input.py",
            indoc! {"
                from util import pi


                def area() -> None:
                    r = pi
                    print(r)
            "},
        ),
        ("util.py", "from math import *\n"),
    ]);
    assert_eq!(
        notes,
        [
            "input.py:1:18: the top level of `__main__` needs the interpreter: it reads `pi`, which `from math import *` may bind",
            "input.py:4:5: `area` needs the interpreter: it reads `pi`, which `from math import *` may bind",
            "util.py:1:1: the top level of `util` needs the interpreter: it has an error",
        ]
    );
}

#[test]
fn fallback_follows_star_import_exports() {
    let notes = fallback(&[
        (
            "input.py",
            indoc! {"
                from util import *
                from listed import *


                def _helper() -> int:
                    return 2


                def hidden() -> int:
                    return 3


                def reader() -> int:
                    return _helper() + hidden()
            "},
        ),
        (
            "util.py",
            indoc! {"
                def _helper() -> int:
                    s = frozenset([1])
                    return 1
            "},
        ),
        (
            "listed.py",
            indoc! {"
                __all__ = ['shown']


                def hidden() -> int:
                    s = frozenset([1])
                    return 1


                def shown() -> int:
                    return 1
            "},
        ),
    ]);
    assert_eq!(
        notes,
        [
            "input.py:1:1: the top level of `__main__` needs the interpreter: it has an error",
            "listed.py:4:5: `hidden` needs the interpreter: it has an error",
            "util.py:1:5: `_helper` needs the interpreter: it has an error",
        ]
    );
}

#[test]
fn fallback_spells_split_names_on_one_line() {
    let notes = fallback(&[
        (
            "input.py",
            indoc! {"
                import util


                def caller() -> int:
                    return (util
                        .h)()
            "},
        ),
        (
            "util.py",
            "def h() -> int:\n    items = frozenset([1])\n    return 1\n",
        ),
    ]);
    assert_eq!(
        notes,
        [
            "input.py:4:5: `caller` needs the interpreter: it calls `util.h`, which needs the interpreter",
            "util.py:1:5: `h` needs the interpreter: it has an error",
        ]
    );
}

#[test]
fn fallback_records_module_attribute_stores() {
    let notes = fallback(&[
        (
            "input.py",
            indoc! {"
                import util


                def reset() -> None:
                    util.X = 2


                def reader() -> int:
                    return util.X
            "},
        ),
        ("util.py", "X: int = 1\n"),
    ]);
    assert_eq!(
        notes,
        [
            "input.py:4:5: `reset` needs the interpreter: it has an error",
            "input.py:8:5: `reader` needs the interpreter: it reads `util.X`, which code in the interpreter binds",
            "util.py:1:1: the top level of `util` needs the interpreter: it binds `X`, which code in the interpreter also binds",
        ]
    );
}

#[test]
fn fallback_spells_names_as_written() {
    let notes = fallback(&[
        (
            "input.py",
            indoc! {"
                import util as u


                def caller() -> int:
                    return u.h()
            "},
        ),
        (
            "util.py",
            "def h() -> int:\n    items = {1}\n    return 1\n",
        ),
    ]);
    assert_eq!(
        notes,
        [
            "input.py:4:5: `caller` needs the interpreter: it calls `u.h`, which needs the interpreter",
            "util.py:1:5: `h` needs the interpreter: it has an error",
        ]
    );
}
