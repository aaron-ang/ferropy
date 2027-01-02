//! Emit a Rust program linked with `ferropy-runtime` from HIR.

#[cfg(test)]
pub(crate) use crate::emit::{Compiles, placement};
pub use crate::emit::{Crate, Sources, count_units, emit_rust};
pub(crate) use crate::emit::{Request, explain, free_threaded, sources};
pub(crate) use ferropy_codegen::{Emission, Unsupported, emit, pretty};
