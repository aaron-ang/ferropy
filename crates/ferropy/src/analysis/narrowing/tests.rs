use indoc::indoc;
use ruff_python_ast::Stmt;

use crate::{analysis::flow, testing};

const CLOSED: &str = "ty narrows a type variable that excludes a subclass or a literal, which \
                      closes https://github.com/astral-sh/ty/issues/5413. When every test with \
                      this message fails, delete `narrowing::unproven`.";

// Report whether ty finds the body of the last `if` statement in `body`
// reachable, where `x` has a type variable as its type and `B` derives from `A`.
fn last_branch_runs(body: &str) -> bool {
    let body = body.replace('\n', "\n    ");
    let source = format!("class A: ...\nclass B(A): ...\ndef f[T](x: T) -> None:\n    {body}");
    testing::with_model(&[("input.py", &source)], |model, module| {
        let Some(Stmt::FunctionDef(function)) = module.last() else {
            unreachable!("the source ends with a function");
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

#[test]
fn excluding_a_class_excludes_its_base() {
    let runs = last_branch_runs(indoc! {"
        if isinstance(x, B):
            return
        if isinstance(x, A):
            print(x)
    "});
    assert!(!runs, "{CLOSED}");
}

#[test]
fn excluding_a_class_from_self_excludes_its_other_base() {
    let value = testing::last_read(
        indoc! {"
            class Other: ...
            class Base:
                def show(self) -> None:
                    if not isinstance(self, Both) and isinstance(self, Other):
                        print(self)
            class Both(Base, Other): ...
        "},
        "self",
    );
    assert_eq!(value, "Never", "{CLOSED}");
}
