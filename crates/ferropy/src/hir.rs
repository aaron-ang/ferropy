//! High-level intermediate resolution boundary between semantic analysis (`ty`)
//! and Rust code generation (`codegen`).

pub(crate) mod arena;
pub(crate) mod body;
pub(crate) use ferropy_hir::builtins;
pub(crate) mod decl;
pub(crate) use ferropy_hir::dunder;
pub(crate) mod expr;
pub(crate) mod metadata;
pub(crate) mod nodes;
pub(crate) mod ops;
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) mod ownership;
pub(crate) mod resolve;
pub(crate) mod span;
pub(crate) mod unwind;
