//! Inspect Python types with [`types_dump::dump_types`] or generate Rust with
//! [`codegen::emit_rust`]. Generation checks the whole file before emitting code.

mod analysis;
pub mod codegen;
pub mod db;
pub mod diagnostics;
mod program;
mod python_version;
pub mod rust_type;
mod syntax;
pub mod types_dump;
mod validation;
