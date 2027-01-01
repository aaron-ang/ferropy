use std::ptr;

use ferropy_hir::span::{Span, Spanned};
use ruff_python_parser::parse_module;
use ruff_text_size::Ranged;

use super::NodeArena;
use crate::hir::span::SpanExt;

#[test]
fn arena_deduplicates_identical_ast_pointers() {
    let parsed = parse_module("x = 1 + 2\n").unwrap();
    let mut arena = NodeArena::default();
    let stmt = &parsed.syntax().body[0];
    let h1 = arena.intern_stmt(stmt);
    let h2 = arena.intern_stmt(stmt);
    assert_eq!(h1, h2);
    assert_eq!(h1.range(), Span::from_text_range(stmt.range()));
    assert!(ptr::eq(arena.stmt(h1), stmt));

    let slice = arena.intern_stmt_slice(&parsed.syntax().body);
    assert_eq!(arena.stmt_slice(slice).len(), 1);
}

#[test]
fn arena_distinguishes_slices_by_pointer_and_length() {
    let parsed = parse_module("x = 1\ny = 2\n").unwrap();
    let body = &parsed.syntax().body;
    let mut arena = NodeArena::default();

    let full = arena.intern_stmt_slice(body);
    let prefix = arena.intern_stmt_slice(&body[..1]);
    let suffix = arena.intern_stmt_slice(&body[1..]);
    let empty_at_start = arena.intern_stmt_slice(&body[..0]);

    assert_ne!(full, prefix);
    assert_ne!(prefix, suffix);
    assert_ne!(prefix, empty_at_start);
    assert_eq!(arena.intern_stmt_slice(body), full);
    assert_eq!(arena.stmt_slice(full).len(), 2);
    assert_eq!(arena.stmt_slice(prefix).len(), 1);
    assert_eq!(arena.stmt_slice(suffix).len(), 1);
    assert_eq!(arena.stmt_slice(empty_at_start).len(), 0);
}
