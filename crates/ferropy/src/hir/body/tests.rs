use indoc::indoc;
use ruff_db::system::SystemPath;

use super::{HirExprKind, HirExprStmtKind, HirStmt};
use crate::analysis::{self, Purpose, classes::Classes};
use crate::hir::decl::HirProgram;
use crate::program::Program;
use crate::rust_type::RustType;
use crate::testing;

#[test]
fn lowers_branches_and_loops_into_hir_body() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                type Alias = int

                def loops(x: int, items: list[int]) -> int:
                    '''Docstring.'''
                    total: int = 0
                    if x > 0:
                        total += x
                    elif x == 0:
                        pass
                    else:
                        return -1

                    for item in items:
                        if item == 0:
                            continue
                        if item < 0:
                            break
                        total += item
                    else:
                        total += 1

                    while total > 10:
                        total -= 1

                    return total
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let hir = HirProgram::lower(&program, &classes, false);

    let module_body = &hir.modules[0].body;
    let entry_stmts = &module_body.block(module_body.entry()).stmts;
    assert_eq!(entry_stmts.len(), 2);
    assert!(matches!(
        module_body.stmt(entry_stmts[0]).kind,
        HirStmt::TypeAlias { .. }
    ));
    assert!(matches!(
        module_body.stmt(entry_stmts[1]).kind,
        HirStmt::FunctionDef { .. }
    ));

    let fn_body = &hir.modules[0].functions[0].body;
    assert!(!fn_body.has_try());
    let fn_stmts = &fn_body.block(fn_body.entry()).stmts;
    assert_eq!(fn_stmts.len(), 6);
    assert!(matches!(
        fn_body.stmt(fn_stmts[0]).kind,
        HirStmt::Expr {
            kind: HirExprStmtKind::Inert,
            ..
        }
    ));
    assert!(matches!(
        fn_body.stmt(fn_stmts[1]).kind,
        HirStmt::AnnAssign { .. }
    ));
    if let HirStmt::If {
        body,
        ref elif_else,
        ..
    } = fn_body.stmt(fn_stmts[2]).kind
    {
        assert_eq!(fn_body.block(body).stmts.len(), 1);
        assert_eq!(elif_else.len(), 2);
        assert!(elif_else[0].test.is_some());
        assert!(elif_else[1].test.is_none());
        assert!(fn_body.block(elif_else[1].body).diverges);
    } else {
        panic!("expected HirStmt::If");
    }
    if let HirStmt::For {
        is_async,
        iter,
        body,
        orelse,
        ..
    } = fn_body.stmt(fn_stmts[3]).kind
    {
        assert!(!is_async);
        assert_eq!(fn_body.expr(iter).ty, Some(RustType::List));
        assert_eq!(fn_body.block(body).stmts.len(), 3);
        assert_eq!(fn_body.block(orelse).stmts.len(), 1);
    } else {
        panic!("expected HirStmt::For");
    }
    assert!(matches!(
        fn_body.stmt(fn_stmts[4]).kind,
        HirStmt::While { .. }
    ));
    assert!(matches!(
        fn_body.stmt(fn_stmts[5]).kind,
        HirStmt::Return { value: Some(_) }
    ));
    assert!(fn_body.block(fn_body.entry()).diverges);
}

#[test]
fn lowers_try_match_and_return_into_hir_body() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                def handle(x: int) -> int:
                    total = 0
                    try:
                        assert x >= 0, 'non-negative'
                    except ValueError as err:
                        raise RuntimeError('bad') from err
                    finally:
                        total += 1

                    match x:
                        case 1:
                            total += 1
                        case _:
                            total += 2
                    return total
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let hir = HirProgram::lower(&program, &classes, false);

    let fn_body = &hir.modules[0].functions[0].body;
    assert!(fn_body.has_try());
    let fn_stmts = &fn_body.block(fn_body.entry()).stmts;
    assert_eq!(fn_stmts.len(), 4);

    if let HirStmt::Try {
        is_star,
        ref handlers,
        finalbody,
        ..
    } = fn_body.stmt(fn_stmts[1]).kind
    {
        assert!(!is_star);
        assert_eq!(handlers.len(), 1);
        assert_eq!(handlers[0].name.as_deref(), Some("err"));
        assert!(fn_body.block(handlers[0].body).diverges);
        assert_eq!(fn_body.block(finalbody).stmts.len(), 1);
    } else {
        panic!("expected HirStmt::Try");
    }

    if let HirStmt::Match {
        subject,
        ref cases,
        exhaustive,
        ..
    } = fn_body.stmt(fn_stmts[2]).kind
    {
        assert!(matches!(fn_body.expr(subject).kind, HirExprKind::Name(_)));
        assert_eq!(cases.len(), 2);
        assert!(exhaustive);
    } else {
        panic!("expected HirStmt::Match");
    }
}

#[test]
fn lowers_with_delete_and_unreachable_pruning() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                class Mgr:
                    def __enter__(self) -> int:
                        return 1
                    def __exit__(self, exc_type: object, exc: object, tb: object) -> None:
                        return None

                def use_mgr() -> int:
                    with Mgr() as val:
                        x = val
                        del x
                        return val
                    return 0
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let hir = HirProgram::lower(&program, &classes, false);

    let fn_body = &hir.modules[0].functions[0].body;
    assert!(!fn_body.has_try());
    let entry_block = fn_body.block(fn_body.entry());
    // Trailing `return 0` is unreachable after diverging `with` block.
    assert_eq!(entry_block.stmts.len(), 1);
    if let HirStmt::With {
        is_async,
        ref items,
        body,
        ..
    } = fn_body.stmt(entry_block.stmts[0]).kind
    {
        assert!(!is_async);
        assert_eq!(items.len(), 1);
        assert!(items[0].optional_vars.is_some());
        let with_stmts = &fn_body.block(body).stmts;
        assert_eq!(with_stmts.len(), 3);
        assert!(matches!(
            fn_body.stmt(with_stmts[0]).kind,
            HirStmt::Assign { .. }
        ));
        assert!(matches!(
            fn_body.stmt(with_stmts[1]).kind,
            HirStmt::Delete { .. }
        ));
        assert!(matches!(
            fn_body.stmt(with_stmts[2]).kind,
            HirStmt::Return { value: Some(_) }
        ));
    } else {
        panic!("expected HirStmt::With");
    }
}
