use std::cell::Cell;

/// The `CPython` release whose numeric semantics a generated program follows.
///
/// Variants are ordered by release, so `python >= Python::V3_14` selects
/// behavior introduced in Python 3.14.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Python {
    /// Python 3.11.
    V3_11,
    /// Python 3.12.
    V3_12,
    /// Python 3.13.
    V3_13,
    /// Python 3.14.
    V3_14,
    /// Python 3.15.
    V3_15,
}

thread_local! {
    static CURRENT: Cell<Python> = const { Cell::new(Python::V3_14) };
}

pub(crate) fn current() -> Python {
    CURRENT.with(Cell::get)
}

pub(crate) fn set(python: Python) {
    CURRENT.with(|current| current.set(python));
}
