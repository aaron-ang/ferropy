use indoc::indoc;
use ruff_db::system::SystemPath;
use ruff_python_ast::Expr;
use ruff_text_size::Ranged;

use super::*;
use crate::analysis::{self, Purpose, classes::Classes, ownership};
use crate::hir::{
    body::HirStmt,
    decl::HirProgram,
    span::{Span, SpanExt},
};
use crate::program::Program;
use crate::testing;

fn analyze_first_function(source: &str, params: &[&str]) -> (Vec<Span>, Vec<bool>) {
    let dir = tempfile::tempdir().unwrap();
    testing::write(dir.path(), &[("sample.py", source)]);
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let lowered = HirProgram::lower(&program, &classes, false);
    let hir = &lowered.modules[0].functions[0].body;
    let result = HirOwnership::analyze(hir, params);

    // Cross-check HirBody CFG liveness directly against Polonius.
    ownership::verify_liveness(result.cfg());
    assert!(result.block(hir.entry()).is_some());
    for &stmt_id in &hir.block(hir.entry()).stmts {
        assert!(result.stmt(stmt_id).is_some());
    }

    let mut ranges = Vec::new();
    let mut moves = Vec::new();
    for event in &result.cfg().events {
        if let Action::Use { movable: true, .. } = event.action {
            ranges.push(event.range);
            moves.push(result.can_move(event.range));
        }
    }
    (ranges, moves)
}

#[test]
fn verifies_hir_branch_and_loop_liveness_with_polonius() {
    let source = indoc! {"
        def f(xs: list[int], cond: bool) -> list[int]:
            if cond:
                ys = xs
                return ys
            for i in range(3):
                print(xs)
            return xs
    "};
    let (ranges, moves) = analyze_first_function(source, &["xs", "cond"]);
    // Uses in order: cond (move), xs in `ys = xs` (move), ys in `return ys` (move),
    // range (not local -> ignored), xs in `print(xs)` (not last: loop + return),
    // xs in `return xs` (move).
    assert_eq!(ranges.len(), 5);
    assert_eq!(moves, vec![true, true, true, false, true]);
}

#[test]
fn verifies_hir_try_except_finally_liveness_with_polonius() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                def g(xs: list[int]) -> list[int]:
                    try:
                        ys = xs
                        print(ys)
                    except ValueError:
                        return xs
                    finally:
                        print(len(xs))
                    return xs
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let lowered = HirProgram::lower(&program, &classes, false);
    let hir = &lowered.modules[0].functions[0].body;
    let result = HirOwnership::analyze(hir, &["xs"]);

    ownership::verify_liveness(result.cfg());

    // `xs` in `ys = xs` cannot move because `except` and `finally` still read `xs`.
    let try_stmt = hir.block(hir.entry()).stmts[0];
    let HirStmt::Try { body: try_body, .. } = &hir.stmt(try_stmt).kind else {
        panic!("expected try");
    };
    let assign_stmt = hir.block(*try_body).stmts[0];
    let HirStmt::Assign { value, .. } = &hir.stmt(assign_stmt).kind else {
        panic!("expected assign");
    };
    let Expr::Name(xs_read) = hir.expr(*value).ast else {
        panic!("expected name");
    };
    assert!(!result.can_move(Span::from_text_range(xs_read.range())));

    // The final `return xs` IS a last use.
    let return_stmt = hir.block(hir.entry()).stmts[1];
    let HirStmt::Return { value: Some(ret) } = &hir.stmt(return_stmt).kind else {
        panic!("expected return");
    };
    assert!(result.can_move(Span::from_text_range(hir.expr(*ret).ast.range())));
}
