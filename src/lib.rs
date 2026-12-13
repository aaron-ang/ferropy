//! Inspect Python types with [`types_dump::dump_types`] or generate Rust with
//! [`codegen::emit_rust`]. Generation checks the whole file before emitting code.

mod analysis;
pub mod codegen;
pub mod db;
mod diagnostics;
pub mod rust_type;
pub mod types_dump;
mod validation;
