use ruff_python_parser::parse_expression;

use super::{bound, targets};

fn names(source: &str, outcome: Option<bool>) -> Vec<String> {
    let parsed = parse_expression(source).expect("valid expression");
    let mut names: Vec<String> = bound(parsed.expr(), outcome)
        .into_iter()
        .map(str::to_owned)
        .collect();
    names.sort();
    names
}

#[test]
fn binds_on_every_path() {
    assert_eq!(names("f((a := 1), [b := 2])", None), ["a", "b"]);
    assert_eq!(names("(a := (b := 1)) < 2 < (c := 3)", None), ["a", "b"]);
    assert_eq!(
        names("(a := x) if (b := y) else (a := z)", None),
        ["a", "b"]
    );
    assert_eq!(names("(a := x) if y else (b := z)", None), [""; 0]);
    assert_eq!(names("[(a := i) for i in x if (b := i)]", None), [""; 0]);
    assert_eq!(names("lambda: (a := 1)", None), [""; 0]);
}

#[test]
fn binds_by_outcome() {
    let both = "(a := x) and (b := y)";
    assert_eq!(names(both, None), ["a"]);
    assert_eq!(names(both, Some(true)), ["a", "b"]);
    assert_eq!(names(both, Some(false)), ["a"]);
    let either = "(a := x) or not ((b := y) and (c := z))";
    assert_eq!(names(either, None), ["a"]);
    assert_eq!(names(either, Some(true)), ["a"]);
    assert_eq!(names(either, Some(false)), ["a", "b", "c"]);
}

// Visiting each operand once per outcome would take 2 ** 60 steps.
#[test]
fn nested_conditions_take_one_traversal() {
    let mut source = "(a := x)".to_owned();
    for depth in 0..60 {
        let op = if depth % 2 == 0 { "or" } else { "and" };
        source = format!("({source} {op} y)");
    }
    assert_eq!(names(&source, None), ["a"]);
}

#[test]
fn finds_targets_outside_lambdas() {
    let source = "f([(a := i) for i in x], y and (b := (c := 1)), lambda: (d := 2))";
    let parsed = parse_expression(source).expect("valid expression");
    let found: Vec<&str> = targets(parsed.expr())
        .into_iter()
        .map(|name| name.id.as_str())
        .collect();
    assert_eq!(found, ["a", "b", "c"]);
}
