//! Pin the gaps in ty's analysis that this module covers. A test fails once ty
//! closes its gap, and its message names the code to change.

use indoc::indoc;

use super::*;
use crate::testing;

const FINALLY: &str = "ty follows this path into `finally`. When every test with this message \
                       fails, let `Scope::try` add regions for a `finally` clause only if \
                       `Raises` finds an exception in the clauses before it, which ty still \
                       ignores.";

const RAISES: &str = "ty sees this exception. Delete its case in `Raises`, and all of `Raises` \
                      with the regions that depend on it when no case is left.";

const STAR: &str = "ty follows one `except*` clause into the next. Delete the regions for \
                    `except*` in `Scope::try` together with `Region::star`.";

// The type that ty gives the last read of `name` in `body`, a function that
// takes `count: int`, `spec: str` and `text: str | None`.
fn last_read(name: &str, body: &str) -> String {
    struct Reads<'n>(&'n str, Option<ExprName>);
    impl<'a> Visitor<'a> for Reads<'_> {
        fn visit_expr(&mut self, expr: &'a Expr) {
            if let Expr::Name(read) = expr
                && read.ctx.is_load()
                && read.id == self.0
            {
                self.1 = Some(read.clone());
            }
            visitor::walk_expr(self, expr);
        }
    }
    let source = function(body);
    testing::with_model(&[("input.py", &source)], |model, body| {
        let mut reads = Reads(name, None);
        reads.visit_body(body);
        let ty = reads.1.unwrap().inferred_type(model).unwrap();
        ty.display(model.db(), &model.program_environment())
            .to_string()
    })
}

// Report whether ty finds the last clause of the `try` statement that ends
// `body` reachable.
fn last_clause_runs(body: &str) -> bool {
    testing::with_model(&[("input.py", &function(body))], |model, module| {
        let Some(Stmt::FunctionDef(function)) = module.last() else {
            unreachable!("the source ends with a function");
        };
        let Some(Stmt::Try(statement)) = function.body.last() else {
            panic!("expected a `try` statement");
        };
        let clause = match &statement.handlers[..] {
            [.., ExceptHandler::ExceptHandler(handler)] => &handler.body,
            [] => &statement.finalbody,
        };
        flow::runs(model, clause)
    })
}

fn function(body: &str) -> String {
    let body = body.replace('\n', "\n    ");
    format!(
        "from typing import NoReturn\n\n\
         def stop() -> NoReturn:\n    raise ValueError\n\n\
         def run(count: int, spec: str, text: str | None) -> None:\n    {body}\n"
    )
}

#[test]
fn ty_ignores_an_exception_that_enters_finally() {
    let read = last_read(
        "done",
        indoc! {"
            done = False
            try:
                print(1 // count)
                done = True
            finally:
                print(done)
        "},
    );
    assert_eq!(read, "Literal[True]", "{FINALLY}");
}

#[test]
fn ty_ignores_a_jump_that_enters_finally() {
    let read = last_read(
        "text",
        indoc! {"
            try:
                if text is None:
                    return
            finally:
                print(text)
        "},
    );
    assert_eq!(read, "str", "{FINALLY}");
}

#[test]
fn ty_ignores_what_finally_stores_before_a_jump() {
    let read = last_read(
        "shown",
        indoc! {"
            shown = None
            for index in range(count):
                try:
                    if index:
                        break
                    continue
                finally:
                    shown = 'x'
            print(shown)
        "},
    );
    assert_eq!(read, "None", "{FINALLY}");
}

#[test]
fn ty_ignores_an_exception_that_a_jump_in_finally_drops() {
    let read = last_read(
        "state",
        indoc! {"
            state = None
            while True:
                try:
                    print(1 // count)
                    state = 'a'
                finally:
                    break
            print(state)
        "},
    );
    assert_eq!(read, r#"Literal["a"]"#, "{FINALLY}");
}

#[test]
fn ty_ignores_a_finally_clause_that_only_an_exception_reaches() {
    let runs = last_clause_runs(indoc! {"
        try:
            stop()
        finally:
            print(count)"});
    assert!(
        !runs,
        "ty reaches this `finally` clause. Let `Scope::try` reject one only if `Raises` finds an \
         exception in the clauses before it, which ty still ignores."
    );
}

#[test]
fn ty_ignores_an_exception_that_finally_raises_after_a_jump() {
    let read = last_read(
        "text",
        indoc! {"
            try:
                try:
                    if text is None:
                        return
                    text = 'a'
                finally:
                    print(1 // count)
            except ZeroDivisionError:
                print(text)
        "},
    );
    assert_eq!(
        read, r#"Literal["a"]"#,
        "ty sees this exception. Delete only the `finalbody` case in `Raises`."
    );
}

#[test]
fn ty_ignores_what_an_earlier_except_star_clause_stores() {
    let read = last_read(
        "flag",
        indoc! {"
            flag = False
            try:
                print(1 // count)
            except* ValueError:
                flag = True
            except* ZeroDivisionError:
                print(flag)
        "},
    );
    assert_eq!(read, "Literal[False]", "{STAR}");
}

#[test]
fn ty_ignores_exceptions_from_formatting() {
    for value in ["{count}", "{count:{spec}}"] {
        let runs = last_clause_runs(&format!(
            "try:\n    shown = f'{value}'\nexcept ValueError:\n    print(count)"
        ));
        assert!(!runs, "{RAISES}");
    }
}

#[test]
fn ty_ignores_exceptions_from_hashing() {
    for display in ["{(count,)}", "{(count,): 1}"] {
        let runs = last_clause_runs(&format!(
            "try:\n    shown = {display}\nexcept TypeError:\n    print(count)"
        ));
        assert!(!runs, "{RAISES}");
    }
}

#[test]
fn ty_records_only_the_type_that_an_augmented_assignment_reads() {
    let source = function("count /= 2");
    let target = testing::with_model(&[("input.py", &source)], |model, module| {
        let Some(Stmt::FunctionDef(function)) = module.last() else {
            unreachable!("the source ends with a function");
        };
        let Some(Stmt::AugAssign(assign)) = function.body.last() else {
            panic!("expected an augmented assignment");
        };
        let ty = assign.target.inferred_type(model).unwrap();
        ty.display(model.db(), &model.program_environment())
            .to_string()
    });
    assert_eq!(
        target, "int",
        "ty records the type that an augmented assignment stores. Delete `Scope::augment` and \
         `Place::augmented`, and visit the target as a store."
    );
}
