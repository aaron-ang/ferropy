use super::*;

fn named(line: &str) -> (String, String) {
    let rejection = parse(line).unwrap();
    (rejection.code, rejection.construct)
}

#[test]
fn names_constructs() {
    let cases = [
        (
            "a.py:1:1: error[unsupported-syntax] docstring is not supported",
            ("unsupported-syntax", "docstring is not supported"),
        ),
        (
            "a.py:13:8: error[unsupported-syntax] importing `math` from outside the source root is not supported yet",
            (
                "unsupported-syntax",
                "importing `…` from outside the source root is not supported yet",
            ),
        ),
        (
            "a.py:3:1: error[unsupported-syntax] `*` between `list[int]` and `int` is not supported yet",
            (
                "unsupported-syntax",
                "`*` between `list` and `int` is not supported yet",
            ),
        ),
        (
            "a.py:3:1: error[unsupported-operation] method `join` of `Literal[\"\"]` is not supported",
            (
                "unsupported-operation",
                "method `join` of `str` is not supported",
            ),
        ),
        (
            "a.py:10:45: error[unsupported-type] `set[str]` has type set[str]",
            ("unsupported-type", "value of type `set`"),
        ),
        (
            "a.py:2:3: error[dynamic-type] `np.ndarray` has type Unknown | None",
            ("dynamic-type", "value of type `Unknown`"),
        ),
        (
            "a.py:2:3: error[unsupported-type] `c` has type Literal[Color.RED]",
            ("unsupported-type", "value of type `Color`"),
        ),
        (
            "a.py:2:3: error[unsupported-type] `f` has type (def f() -> int) | (def g() -> int)",
            ("unsupported-type", "value of type `callable`"),
        ),
        (
            "a.py:2:3: error[missing-annotation] unannotated parameter `graph`",
            ("missing-annotation", "unannotated parameter `…`"),
        ),
    ];
    for (line, (code, construct)) in cases {
        assert_eq!(
            named(line),
            (code.to_owned(), construct.to_owned()),
            "{line}"
        );
    }
}

#[test]
fn skips_warnings_and_other_lines() {
    assert!(parse("a.py:1:1: warning[unused-ignore-comment] Unused").is_none());
    assert!(parse("Error: internal error").is_none());
}
