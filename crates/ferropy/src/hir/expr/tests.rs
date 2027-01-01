use indoc::indoc;
use ruff_db::system::SystemPath;
use ruff_python_ast::{BoolOp, Operator, UnaryOp};

use super::HirExpr;
use crate::analysis::{self, Purpose, classes::Classes};
use crate::hir::{body::HirStmt, decl::HirProgram};
use crate::program::Program;
use crate::rust_type::RustType;
use crate::testing;

#[test]
fn lowers_recursive_operators_and_conditionals() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                def compute(xs: list[int], flag: bool) -> int:
                    total = (-xs[0] + 1) if (flag and len(xs) > 0) else 0
                    return total
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let lowered = HirProgram::lower(&program, &classes, false);
    let body = &lowered.modules[0].functions[0].body;
    let stmts = &body.block(body.entry()).stmts;

    let HirStmt::Assign { value: if_id, .. } = &body.stmt(stmts[0]).kind else {
        panic!("expected assign");
    };
    let HirExpr::IfExp {
        test,
        body: then_id,
        orelse,
        ..
    } = &body.expr(*if_id).kind
    else {
        panic!("expected IfExp");
    };
    assert_eq!(body.expr(*if_id).ty, Some(RustType::Int));
    assert!(matches!(
        body.expr(*test).kind,
        HirExpr::BoolOp {
            op: BoolOp::And,
            ..
        }
    ));
    assert!(matches!(body.expr(*orelse).kind, HirExpr::Number(_)));
    let HirExpr::BinOp {
        left,
        op: Operator::Add,
        right,
        ..
    } = &body.expr(*then_id).kind
    else {
        panic!("expected BinOp::Add");
    };
    assert!(matches!(body.expr(*right).kind, HirExpr::Number(_)));
    let HirExpr::UnaryOp {
        op: UnaryOp::USub,
        operand,
        ..
    } = &body.expr(*left).kind
    else {
        panic!("expected UnaryOp::USub");
    };
    assert!(matches!(
        body.expr(*operand).kind,
        HirExpr::Subscript { .. }
    ));
}

#[test]
fn lowers_containers_slices_comprehensions_and_fstrings() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                def render(xs: list[int], total: int) -> str:
                    pairs = {total: [total, (1, 2)], 3: {4}}
                    sliced = xs[1:3:1]
                    comp = [n + 1 for n in sliced]
                    return f'{total}:{len(comp)}:{len(pairs)}'
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let lowered = HirProgram::lower(&program, &classes, false);
    let body = &lowered.modules[0].functions[0].body;
    let stmts = &body.block(body.entry()).stmts;

    let HirStmt::Assign { value: dict_id, .. } = &body.stmt(stmts[0]).kind else {
        panic!("expected dict assign");
    };
    assert!(body.expr(*dict_id).kind.is_allocation());
    let HirExpr::Dict { items, .. } = &body.expr(*dict_id).kind else {
        panic!("expected Dict");
    };
    assert_eq!(items.len(), 2);
    assert!(matches!(body.expr(items[0].1).kind, HirExpr::List { .. }));
    assert!(matches!(body.expr(items[1].1).kind, HirExpr::Set { .. }));

    let HirStmt::Assign {
        value: slice_sub, ..
    } = &body.stmt(stmts[1]).kind
    else {
        panic!("expected slice assign");
    };
    let HirExpr::Subscript { slice, .. } = &body.expr(*slice_sub).kind else {
        panic!("expected Subscript");
    };
    assert!(matches!(
        body.expr(*slice).kind,
        HirExpr::Slice {
            lower: Some(_),
            upper: Some(_),
            step: Some(_),
        }
    ));

    let HirStmt::Assign { value: comp_id, .. } = &body.stmt(stmts[2]).kind else {
        panic!("expected comp assign");
    };
    assert!(matches!(body.expr(*comp_id).kind, HirExpr::ListComp { .. }));

    let HirStmt::Return {
        value: Some(ret_id),
    } = &body.stmt(stmts[3]).kind
    else {
        panic!("expected return");
    };
    let HirExpr::FString { interpolations, .. } = &body.expr(*ret_id).kind else {
        panic!("expected FString");
    };
    assert_eq!(interpolations.len(), 3);
    assert!(matches!(
        body.expr(interpolations[0]).kind,
        HirExpr::Name(_)
    ));
    assert!(matches!(
        body.expr(interpolations[1]).kind,
        HirExpr::Call { .. }
    ));
}
