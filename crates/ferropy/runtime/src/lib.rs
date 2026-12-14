//! Python value semantics for generated Rust programs.

mod compare;
pub mod complex;
mod dict;
mod error;
mod float;
pub mod format;
mod identity;
mod int;
mod list;
mod module;
mod number;
mod python;
mod range;
mod repr;
pub mod stdio;
pub mod strings;
mod tuple;
mod value;

pub use dict::{DictIter, PyDict, View};
pub use error::{Result, RuntimeError};
pub use identity::{Identity, constant, fresh};
pub use int::PyInt;
pub use list::{ListIter, PyList};
pub use module::{Global, Module, Owner};
pub use num_complex::Complex64;
pub use number::{Op, PyNumber};
pub use python::Python;
pub use range::{Range, range};
pub use tuple::{PyTuple, TupleIter};
pub use value::{Class, Value};

// Python programs allocate many small strings and containers, and the
// platform allocator spent much of the benchmarks' time in malloc and free.
// Every program links the runtime, so it chooses the allocator. A library's
// dependents choose their own, so libraries turn the feature off.
#[cfg(feature = "mimalloc")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;
