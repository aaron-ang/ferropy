//! Python value semantics for generated Rust programs.
//!
//! Containers may nest to any depth. Comparison, ordering, hashing, `repr`,
//! `str`, `format` and dropping keep their work on the heap rather than the
//! Rust stack, so they finish where `CPython` would raise `RecursionError` or
//! exhaust its stack. Only a comparison that never ends, such as one between
//! two distinct containers that contain themselves, raises `RecursionError`.

#![warn(missing_docs)]

pub mod arguments;
pub mod asyncio;
mod bytes;
mod cell;
mod class;
mod compare;
pub mod complex;
pub mod conversion;
mod deferred;
mod dict;
pub mod enumeration;
mod error;
mod float;
pub mod format;
pub mod function;
mod generator;
mod hash;
mod identity;
mod int;
mod iterable;
mod key;
mod layout;
pub mod lazy;
mod list;
pub mod math;
mod module;
mod number;
pub mod object;
pub mod order;
pub mod parse;
pub mod patterns;
mod power;
mod python;
mod range;
mod repeat;
mod repr;
mod set;
mod slice;
pub mod small_int;
pub mod stdio;
pub mod strings;
mod sum;
pub mod sys;
mod truth;
mod tuple;
mod value;
mod weakref;

pub use bytes::{Encoding, Errors, PyBytes};
pub use cell::Cell;
pub use class::Class;
pub use compare::Order;
pub use dict::{DictIter, DictReverse, PyDict, PyDictView, View};
use error::raise;
pub use error::{Error, Exception, ExceptionKind, Exit, GroupState, Raisable, Result, Unhandled};
pub use function::Function;
pub use generator::{
    AsyncGenerator, Coroutine, Generator, Items, Yields, aiter, chained, generate, skipped, yielded,
};
pub use identity::{Identity, fresh};
pub use int::{IntRepr, PyInt};
pub use iterable::Iterable;
pub use list::{ListIter, PyList};
pub use module::{Global, Module, Owner, Unbind};
pub use num_complex::Complex64;
pub use number::{Op, PyNumber};
pub use object::{AnyObject, Attribute, Description, Extra, Finalizer, Handle, Instance, Object};
pub use python::Python;
pub use range::{PyRange, Range, range, range_contains, range_length, range_truth};
pub use set::{PyFrozenSet, PySet, SetIter, Source};
pub use slice::{PySlice, Slice};
pub use truth::{Truth, TryTruth};
pub use tuple::{PyTuple, TupleIter};
pub use value::Value;
pub use weakref::{WeakRef, WeakRefs};

/// The global allocator that generated programs install. Benchmarks favored
/// mimalloc for small allocations.
#[cfg(feature = "mimalloc")]
pub use mimalloc::MiMalloc as Allocator;

#[cfg(kani)]
#[path = "../../../ferropy-runtime/proofs.rs"]
mod proofs;
