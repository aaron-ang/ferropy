use std::ptr;

use ferropy_hir::span::{Span, Spanned};
use ruff_python_parser::parse_module;
use ruff_text_size::Ranged;

use super::NodeArena;
use crate::hir::span::SpanExt;

#[test]
fn arena_deduplicates_identical_ast_pointers() {
    let parsed = parse_module("x = 1 + 2\n").unwrap();
    let arena = NodeArena::default();
    let stmt = &parsed.syntax().body[0];
    let h1 = arena.intern_stmt(stmt);
    let h2 = arena.intern_stmt(stmt);
    assert_eq!(h1, h2);
    assert_eq!(h1.range(), Span::from_text_range(stmt.range()));
    assert!(ptr::eq(arena.stmt(h1), stmt));

    let slice = arena.intern_stmt_slice(&parsed.syntax().body);
    assert_eq!(arena.stmt_slice(slice).len(), 1);
}
