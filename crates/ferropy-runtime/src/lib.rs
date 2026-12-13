//! Python scalar semantics for generated Rust programs.

pub mod complex;
mod error;
mod float;
mod int;
mod number;
mod python;
pub mod strings;

pub use error::{Result, RuntimeError};
pub use int::PyInt;
pub use num_complex::Complex64;
pub use number::{Op, PyNumber};
pub use python::Python;
