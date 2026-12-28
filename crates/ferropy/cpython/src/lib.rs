//! Keep raw C API calls, object layout access, and interpreter watchers inside
//! this crate so generated mixed code uses safe operations.

#![warn(missing_docs)]

mod boxing;
#[cfg(feature = "extension")]
pub mod bundle;
#[cfg(any(Py_3_12, feature = "extension"))]
mod capi;
pub mod classes;
mod define;
pub mod dict;
pub mod entry;
pub mod errors;
pub mod eval;
#[cfg(feature = "extension")]
pub mod extension;
pub mod finder;
mod float;
mod flow;
pub mod functions;
mod globals;
#[cfg(Py_3_12)]
pub mod groups;
mod guard;
mod int;
pub mod iter;
mod layout;
pub mod list;
mod number;
pub mod object;
pub mod supers;
mod traceback;
pub mod unpack;

pub use boxing::int as box_int;
pub use define::define;
pub use float::{Float, Operand};
pub use flow::Flow;
pub use globals::{Global, builtins};
pub use guard::guard;
pub use int::Int;
pub use traceback::Site;
