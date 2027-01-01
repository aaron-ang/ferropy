//! Inspect Python types with [`types_dump::dump_types`], generate Rust with
//! [`codegen::emit_rust`] or compile a native binary with [`build::build`].
//! Generation checks the whole file before emitting code.

#![warn(missing_docs)]

mod analysis;
pub mod build;
mod c_abi;
pub mod codegen;
mod config;
mod cpython;
pub mod db;
pub mod diagnostics;
mod emit;
mod exports;
mod hir;
mod library;
mod marker;
mod program;
mod python_version;
pub mod rust_type;
mod syntax;
#[cfg(test)]
mod testing;
mod third_party;
pub mod types_dump;
mod units;
mod validation;

#[doc(hidden)]
pub use c_abi::SUPPORT as C_ABI_SUPPORT;
pub use config::{
    DEFAULT_PYTHON_RELEASE, FREE_THREADED_PYTHON_RELEASES, PYTHON_RELEASES, RUST_EDITION,
};
pub use python_version::Release;
