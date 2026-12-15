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

fn report_program(files: &Files) -> String {
    rejection(files, &["--output-format", "concise"])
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
