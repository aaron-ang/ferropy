//! Frontend-independent HIR vocabulary shared by semantic analysis,
//! validation, and Rust code generation.
//!
//! This crate intentionally has no `ty_*` or `ruff_*` dependencies so Cargo
//! enforces that pure HIR types stay decoupled from the Python frontend.

pub mod builtins;
pub mod dunder;
pub mod library;
pub mod ops;
pub mod rust_type;
pub mod span;
