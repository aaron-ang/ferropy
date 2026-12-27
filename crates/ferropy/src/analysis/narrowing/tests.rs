use indoc::indoc;
use ruff_python_ast::Stmt;

use crate::{analysis::flow, testing};

const CLOSED: &str = "ty narrows a type variable that excludes `bool` or a literal. When every \
                      test with this message fails, delete `narrowing`.";

// Report whether ty finds the body of the last `if` statement in `body`
// reachable, where `x` has a type variable as its type.
fn last_branch_runs(body: &str) -> bool {
    let body = body.replace('\n', "\n    ");
    let source = format!("def f[T](x: T) -> None:\n    {body}");
    testing::with_model(&[("input.py", &source)], |model, module| {
        let [Stmt::FunctionDef(function)] = module else {
            unreachable!("the source holds a function");
        };
        let Some(Stmt::If(statement)) = function.body.last() else {
            panic!("expected an `if` statement");
        };
        flow::runs(model, &statement.body)
    })
}

#[test]
fn excluding_a_bool_excludes_an_int() {
    let runs = last_branch_runs(indoc! {"
        if isinstance(x, bool):
            return
        if isinstance(x, int):
            print(x)
    "});
    assert!(!runs, "{CLOSED}");
}

#[test]
fn excluding_a_literal_excludes_its_class() {
    let runs = last_branch_runs(indoc! {"
        if x == 1:
            return
        if isinstance(x, int):
            print(x)
    "});
    assert!(!runs, "{CLOSED}");
}
