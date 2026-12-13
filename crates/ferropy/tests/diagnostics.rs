use std::{fs, process::Command};

use indoc::indoc;

fn report(source: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("input.py"), source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_ferropy"))
        .current_dir(dir.path())
        .args(["--emit-rust", "input.py"])
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert_eq!(output.status.code(), Some(1), "{error}");
    assert!(output.stdout.is_empty(), "{source}");
    error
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
    let positions = errors
        .lines()
        .filter_map(|line| {
            line.split_once(": invalid-argument-type:")
                .map(|(position, _)| position)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        positions,
        ["Error: input.py:5:12", "input.py:6:12"],
        "{errors}"
    );
    assert!(
        report(include_str!("fixtures/type_error.py"))
            .contains("input.py:5:17: invalid-argument-type:")
    );
}

const MIXED: &str = include_str!("fixtures/mixed.py");

#[test]
fn mixed_reports_every_type() {
    let errors = report(MIXED);
    for expected in [
        "4:25: unsupported-type: `set[float]` has type set[float]",
        "6:18: unsupported-type: `prices` has type set[float]",
        "11:1: missing-annotation: unannotated return for `untyped`",
        "11:13: missing-annotation: unannotated parameter `x`",
        "12:12: dynamic-type: `x` has type Unknown",
        "12:12: dynamic-type: `x + 1` has type Unknown",
        "15:1: dynamic-type: `config` has type Any",
        "15:10: dynamic-type: `json.loads(\"{}\")` has type Any",
    ] {
        assert_eq!(errors.matches(expected).count(), 1, "{expected}\n{errors}");
    }
}

#[test]
fn unused_function_and_repeated_dynamic_values() {
    let errors = report(indoc! {"
        print(1)
        def unused(x):
            print(x)
            return x
    "});
    assert!(errors.contains("2:1: missing-annotation:"), "{errors}");
    assert!(errors.contains("2:12: missing-annotation:"), "{errors}");
    assert_eq!(errors.matches("dynamic-type: `x`").count(), 2, "{errors}");
}

#[test]
fn dynamic_union() {
    let errors = report(include_str!("fixtures/dynamic_union.py"));
    assert!(
        errors.contains("5:12: dynamic-type: `value` has type"),
        "{errors}"
    );
    assert!(errors.contains("Any"), "{errors}");
}

#[test]
fn combines_ty_and_mapping_errors() {
    let errors = report(indoc! {"
        print(missing)
        def f(x):
            return x
        values = {1, 2}
    "});
    for code in [
        "unresolved-reference",
        "missing-annotation",
        "dynamic-type",
        "unsupported-type",
    ] {
        assert!(errors.contains(code), "{errors}");
    }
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
    assert!(
        errors.contains("input.py:1:14: unresolved-reference:"),
        "{errors}"
    );
    let errors = report("x = {\n 1, 2\n}\n");
    assert_eq!(errors.lines().count(), 2, "{errors}");
    assert!(errors.contains(r"`{\n 1, 2\n}`"), "{errors}");
}

#[test]
fn syntax_errors_skip_type_inference() {
    let errors = report("x = )\ny = )\n");
    for line in [1, 2] {
        assert!(
            errors.contains(&format!("input.py:{line}:5: invalid-syntax:")),
            "{errors}"
        );
    }
    assert!(
        errors.lines().all(|line| line.contains("invalid-syntax:")),
        "{errors}"
    );
}

#[test]
fn inspection_still_accepts_mixed_types() {
    let output = Command::new(env!("CARGO_BIN_EXE_ferropy"))
        .arg("tests/fixtures/mixed.py")
        .output()
        .unwrap();
    assert!(output.status.success());
    assert_eq!(output.stderr, b"");
    let dump = String::from_utf8(output.stdout).unwrap();
    assert_eq!(dump.matches("Err(Dynamic)").count(), 4);
}

#[test]
fn checks_builtin_arguments_and_value_contexts() {
    let errors = report(indoc! {"
        def f(x):
            for i in range(x):
                print(x)
        y = abs(len(range(2)))
        z = range(2)
    "});
    for position in ["2:20", "3:15"] {
        assert!(
            errors.contains(&format!("{position}: dynamic-type: `x`")),
            "{errors}"
        );
    }
    // Only `for` headers consume a range without a value type.
    assert_eq!(
        errors.matches("unsupported-type: `range(2)`").count(),
        2,
        "{errors}"
    );
}

#[test]
fn unpacking_target_checks_each_name() {
    let errors = report(indoc! {"
        def f(x):
            a, b = x
            return a
    "});
    for expected in [
        "2:5: dynamic-type: `a` has type Unknown",
        "2:8: dynamic-type: `b` has type Unknown",
    ] {
        assert!(errors.contains(expected), "{errors}");
    }
    assert!(!errors.contains("missing-type"), "{errors}");
}

#[test]
fn truthiness_narrowing_preserves_dynamic_types() {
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
    assert!(errors.contains("4:15: dynamic-type: `x`"), "{errors}");
    assert!(errors.contains("8:15: dynamic-type: `y`"), "{errors}");
}

#[test]
fn range_iterators_still_check_bounds_and_filters() {
    let errors = report(indoc! {"
        def f(n):
            return {i for i in range(n) if n}
    "});
    assert!(!errors.contains("unsupported-type: `range(n)`"), "{errors}");
    assert_eq!(errors.matches("dynamic-type: `n`").count(), 2, "{errors}");
    assert!(
        errors.contains("unsupported-type: `{i for i in range(n) if n}`"),
        "{errors}"
    );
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
        "2:16: unsupported-union: `x` has union type str | list[int] where it needs one type",
        "5:11: unsupported-union: `x` has union type str | list[str] where it needs one type",
        "8:19: unsupported-union: `xs` has union type list[str] | str where it needs one type",
        "10:43: unsupported-class: `type(None)` is not a builtin class that isinstance supports",
    ] {
        assert!(errors.contains(expected), "{errors}");
    }
}
