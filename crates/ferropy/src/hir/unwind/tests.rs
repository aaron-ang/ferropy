use indoc::indoc;
use ruff_db::system::SystemPath;

use super::*;
use crate::analysis::{self, Purpose, classes::Classes};
use crate::hir::{body::HirStmt, decl};
use crate::program::Program;
use crate::testing;

#[test]
fn routes_try_finally_exits_and_marks_enclosing_loop_label() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                def f(xs: list[int]) -> int:
                    for x in xs:
                        try:
                            if x > 2:
                                break
                            return 10 // x
                        except ZeroDivisionError:
                            continue
                        finally:
                            print(x)
                    return 0
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let (lowered, _) = decl::lower(&program, &classes, false);
    let hir = &lowered.modules[0].functions[0].body;
    let unwind = hir.unwind();

    let entry = hir.block(hir.entry());
    let for_stmt = entry.stmts[0];
    let loop_info = unwind.loop_info(for_stmt);
    assert!(loop_info.breaks);
    assert!(loop_info.continues);
    assert!(loop_info.breaks_across_block);
    assert!(loop_info.continues_across_block);

    let HirStmt::For { body: for_body, .. } = &hir.stmt(for_stmt).kind else {
        panic!("expected for statement");
    };
    let try_stmt = hir.block(*for_body).stmts[0];
    let HirStmt::Try {
        body: try_body,
        handlers,
        ..
    } = &hir.stmt(try_stmt).kind
    else {
        panic!("expected try statement");
    };

    let try_block = hir.block(*try_body);
    let HirStmt::If { body: if_body, .. } = &hir.stmt(try_block.stmts[0]).kind else {
        panic!("expected if statement");
    };
    let break_stmt = hir.block(*if_body).stmts[0];
    let return_stmt = try_block.stmts[1];
    let continue_stmt = hir.block(handlers[0].body).stmts[0];

    assert_eq!(
        unwind.exit_target(break_stmt),
        Some(ExitTarget::Finally {
            owner: try_stmt,
            kind: ExitKind::Break,
        })
    );
    assert_eq!(
        unwind.exit_target(return_stmt),
        Some(ExitTarget::Finally {
            owner: try_stmt,
            kind: ExitKind::Return,
        })
    );
    assert_eq!(
        unwind.exit_target(continue_stmt),
        Some(ExitTarget::Finally {
            owner: try_stmt,
            kind: ExitKind::Continue,
        })
    );
}

#[test]
fn routes_raise_inside_try_and_break_crossing_try() {
    let dir = tempfile::tempdir().unwrap();
    testing::write(
        dir.path(),
        &[(
            "sample.py",
            indoc! {"
                def f(xs: list[int]) -> int:
                    for x in xs:
                        try:
                            if x == 0:
                                raise ValueError('zero')
                            break
                        except ValueError:
                            continue
                    return 1
            "},
        )],
    );
    let path = dir.path().join("sample.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit).unwrap();
    let program = Program::load(&db, file, path, "sample", None);
    let classes = Classes::collect(&program);
    let (lowered, _) = decl::lower(&program, &classes, false);
    let hir = &lowered.modules[0].functions[0].body;
    let unwind = hir.unwind();

    let for_stmt = hir.block(hir.entry()).stmts[0];
    let loop_info = unwind.loop_info(for_stmt);
    assert!(loop_info.breaks_across_block);
    assert!(loop_info.continues_across_block);

    let HirStmt::For { body: for_body, .. } = &hir.stmt(for_stmt).kind else {
        panic!("expected for statement");
    };
    let try_stmt = hir.block(*for_body).stmts[0];
    let HirStmt::Try {
        body: try_body,
        handlers,
        ..
    } = &hir.stmt(try_stmt).kind
    else {
        panic!("expected try statement");
    };

    let try_block = hir.block(*try_body);
    let HirStmt::If { body: if_body, .. } = &hir.stmt(try_block.stmts[0]).kind else {
        panic!("expected if statement");
    };
    let raise_stmt = hir.block(*if_body).stmts[0];
    let break_stmt = try_block.stmts[1];
    let continue_stmt = hir.block(handlers[0].body).stmts[0];

    assert_eq!(
        unwind.exit_target(raise_stmt),
        Some(ExitTarget::Try { try_stmt })
    );
    assert_eq!(
        unwind.exit_target(break_stmt),
        Some(ExitTarget::Loop {
            loop_stmt: for_stmt,
        })
    );
    assert_eq!(
        unwind.exit_target(continue_stmt),
        Some(ExitTarget::Loop {
            loop_stmt: for_stmt,
        })
    );
}
