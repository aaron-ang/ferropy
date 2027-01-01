use num_traits::Zero;

use crate::{
    AnyObject, AsyncGenerator, Class, Complex64, Coroutine, Exception, Function, Generator,
    Instance, Object, PyBytes, PyDict, PyFrozenSet, PyInt, PyList, PyNumber, PySet, PySlice,
    PyTuple, Result, Source, Value, WeakRef, asyncio::Future,
};

/// Python truth testing without consuming a value.
pub trait Truth {
    /// Return Python's truth value.
    #[must_use]
    fn truth(&self) -> bool;
}

/// Python truth testing for a value that can hold an object of the program,
/// whose `__bool__` or `__len__` can raise.
pub trait TryTruth {
    /// Return Python's truth value, calling the methods of an object.
    ///
    /// # Errors
    ///
    /// Raises what `__bool__` or `__len__` raises.
    fn try_truth(&self) -> Result<bool>;
}

impl Truth for () {
    fn truth(&self) -> bool {
        false
    }
}

impl Truth for bool {
    fn truth(&self) -> bool {
        *self
    }
}

impl Truth for PyInt {
    fn truth(&self) -> bool {
        !self.is_zero()
    }
}

impl Truth for f64 {
    fn truth(&self) -> bool {
        !self.is_zero()
    }
}

impl Truth for Complex64 {
    fn truth(&self) -> bool {
        !self.is_zero()
    }
}

impl Truth for str {
    fn truth(&self) -> bool {
        !self.is_empty()
    }
}

impl Truth for String {
    fn truth(&self) -> bool {
        self.as_str().truth()
    }
}

impl Truth for PyBytes {
    fn truth(&self) -> bool {
        !self.contents().is_empty()
    }
}

impl Truth for PyList {
    fn truth(&self) -> bool {
        self.len() != 0
    }
}

impl Truth for PyDict {
    fn truth(&self) -> bool {
        self.len() != 0
    }
}

impl Truth for PyTuple {
    fn truth(&self) -> bool {
        !self.values().is_empty()
    }
}

impl Truth for PySet {
    fn truth(&self) -> bool {
        self.len() != 0
    }
}

impl Truth for PyFrozenSet {
    fn truth(&self) -> bool {
        self.len() != 0
    }
}

impl Truth for PySlice {
    fn truth(&self) -> bool {
        true
    }
}

impl<T: Instance> Truth for Object<T> {
    fn truth(&self) -> bool {
        true
    }
}

impl Truth for Function {
    fn truth(&self) -> bool {
        true
    }
}

// A class has no `__bool__` of its own, so it is true.
impl Truth for Class {
    fn truth(&self) -> bool {
        true
    }
}

impl Truth for Coroutine {
    fn truth(&self) -> bool {
        true
    }
}

impl Truth for AsyncGenerator {
    fn truth(&self) -> bool {
        true
    }
}

impl Truth for Generator {
    fn truth(&self) -> bool {
        true
    }
}

impl Truth for Future {
    fn truth(&self) -> bool {
        true
    }
}

impl Truth for WeakRef {
    fn truth(&self) -> bool {
        true
    }
}

impl TryTruth for Generator {
    fn try_truth(&self) -> Result<bool> {
        self.object().map_or(Ok(true), |object| object.truth())
    }
}

impl Truth for Exception {
    fn truth(&self) -> bool {
        true
    }
}

impl TryTruth for Exception {
    fn try_truth(&self) -> Result<bool> {
        self.held_object().map_or(Ok(true), AnyObject::truth)
    }
}

impl TryTruth for Function {
    fn try_truth(&self) -> Result<bool> {
        self.held_object().map_or(Ok(true), |object| object.truth())
    }
}

impl<T: Truth> Truth for Option<T> {
    fn truth(&self) -> bool {
        self.as_ref().is_some_and(Truth::truth)
    }
}

impl<T: TryTruth> TryTruth for Option<T> {
    fn try_truth(&self) -> Result<bool> {
        self.as_ref().map_or(Ok(false), TryTruth::try_truth)
    }
}

impl Truth for PyNumber {
    fn truth(&self) -> bool {
        match self {
            Self::Bool(value) => value.truth(),
            Self::Int(value) => value.truth(),
            Self::Float(value) => value.truth(),
            Self::Complex(value) => value.truth(),
        }
    }
}

impl Truth for Value {
    fn truth(&self) -> bool {
        match self {
            Self::None => false,
            Self::Bool(value) => value.truth(),
            Self::Int(value) => value.truth(),
            Self::Float(value) => value.truth(),
            Self::Complex(value) => value.truth(),
            Self::Str(value) => value.truth(),
            Self::Bytes(value) => value.truth(),
            Self::List(value) => value.truth(),
            Self::Dict(value) => value.truth(),
            Self::Tuple(value) => value.truth(),
            Self::Set(value) => value.truth(),
            Self::FrozenSet(value) => value.truth(),
            Self::Slice(value) => value.truth(),
            Self::Range(value) => value.truth(),
            Self::DictView(value) => value.truth(),
            Self::Object(_)
            | Self::Class(_)
            | Self::Coroutine(_)
            | Self::AsyncGenerator(_)
            | Self::Generator(_)
            | Self::Future(_)
            | Self::WeakRef(_) => true,
            Self::Function(value) => value.truth(),
        }
    }
}

impl TryTruth for Value {
    fn try_truth(&self) -> Result<bool> {
        match self {
            Self::Object(object) => object.truth(),
            other => Ok(Truth::truth(other)),
        }
    }
}

impl Source {
    /// Report whether an item is true, as `any` does. Items after the first
    /// true one are not read.
    ///
    /// # Errors
    ///
    /// Raises what iterating the items raises, and what the `__bool__` or
    /// `__len__` of an item raises.
    pub fn any(self) -> Result<bool> {
        for item in self.start()? {
            if item?.try_truth()? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Report whether every item is true, as `all` does. Items after the
    /// first false one are not read.
    ///
    /// # Errors
    ///
    /// As [`Self::any`] does.
    pub fn all(self) -> Result<bool> {
        for item in self.start()? {
            if !item?.try_truth()? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
