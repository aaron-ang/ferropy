use indoc::indoc;
use ruff_db::system::SystemPath;

use super::{HirConversion, HirExpr, HirFStringPart};
use crate::analysis::{self, Purpose, classes::Classes};
use crate::hir::{
    body::HirStmt,
    decl::HirProgram,
    ops::{HirBoolOp, HirCmpOp, HirOperator, HirUnaryOp},
};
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
            op: HirBoolOp::And,
            ..
        }
    ));
    assert!(matches!(body.expr(*orelse).kind, HirExpr::Number(_)));
    let HirExpr::BinOp {
        left,
        op: HirOperator::Add,
        right,
        ..
    } = &body.expr(*then_id).kind
    else {
        panic!("expected BinOp::Add");
    };
    assert!(matches!(body.expr(*right).kind, HirExpr::Number(_)));
    let HirExpr::UnaryOp {
        op: HirUnaryOp::USub,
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
    let HirExpr::FString { parts } = &body.expr(*ret_id).kind else {
        panic!("expected FString");
    };
    let fields: Vec<_> = parts
        .iter()
        .filter_map(|part| match part {
            HirFStringPart::Field {
                expr,
                conversion,
                format_spec,
                ..
            } => Some((*expr, *conversion, format_spec.is_some())),
            HirFStringPart::Literal(_) => None,
        })
        .collect();
    assert_eq!(fields.len(), 3);
    assert_eq!(fields[0].1, HirConversion::None);
    assert!(!fields[0].2);
    assert!(matches!(body.expr(fields[0].0).kind, HirExpr::Name(_)));
    assert!(matches!(body.expr(fields[1].0).kind, HirExpr::Call { .. }));
}

#[test]
fn lowers_compare_ops_and_fstring_specs() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                def check(x: int, width: int) -> str:
                    ok = 0 < x <= width
                    return f'{x=!r:{width}}' if ok else ''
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

    let HirStmt::Assign { value: cmp_id, .. } = &body.stmt(stmts[0]).kind else {
        panic!("expected assign");
    };
    let HirExpr::Compare { ops, operands, .. } = &body.expr(*cmp_id).kind else {
        panic!("expected Compare");
    };
    assert_eq!(ops, &[HirCmpOp::Lt, HirCmpOp::LtE]);
    assert_eq!(operands.len(), 3);

    let HirStmt::Return {
        value: Some(ret_id),
    } = &body.stmt(stmts[1]).kind
    else {
        panic!("expected return");
    };
    let HirExpr::IfExp { body: fstr_id, .. } = &body.expr(*ret_id).kind else {
        panic!("expected IfExp");
    };
    let HirExpr::FString { parts } = &body.expr(*fstr_id).kind else {
        panic!("expected FString");
    };
    let [
        HirFStringPart::Field {
            expr,
            debug_text: Some(debug),
            conversion: HirConversion::Repr,
            format_spec: Some(spec),
        },
    ] = parts.as_slice()
    else {
        panic!("expected single debug field with format spec");
    };
    assert_eq!(debug, "x=");
    assert!(matches!(body.expr(*expr).kind, HirExpr::Name(_)));
    assert_eq!(spec.len(), 1);
    assert!(matches!(spec[0], HirFStringPart::Field { .. }));
}
