//! What code that ferropy generates for mixed programs calls to run on
//! `CPython` objects.
//!
//! The crate builds on `PyO3`'s safe API: values are `Bound` references, errors
//! are `PyErr`s in a `PyResult`, and every call takes the GIL token. It adds
//! only what `PyO3` lacks: ints and floats with native fast arms, cached global
//! lookups, `raise` and `except` as `CPython` runs them, the object layouts the
//! fast arms read, and boxing of runtime values. It also connects native code
//! to the interpreter: it imports modules whose top level runs natively,
//! attaches native bodies to the functions their source defines, and stops
//! the process when native code panics. Raw `pyo3::ffi` calls, layout reads
//! and the watchers stay inside this crate, never in generated code.

mod boxing;
#[cfg(Py_3_12)]
mod capi;
pub mod classes;
mod define;
pub mod entry;
pub mod errors;
pub mod eval;
pub mod finder;
mod float;
mod flow;
pub mod functions;
mod globals;
mod guard;
mod int;
mod layout;
mod number;
pub mod object;
pub mod supers;
mod traceback;

pub use boxing::int as box_int;
pub use define::define;
pub use float::{Float, Operand};
pub use flow::Flow;
pub use globals::{Global, builtins};
pub use guard::guard;
pub use int::Int;
pub use traceback::Site;
