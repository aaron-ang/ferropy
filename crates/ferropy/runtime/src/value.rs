//! Tagged Python values stored in containers.

use std::{array, mem};

use crate::{
    Complex64, PyDict, PyInt, PyList, PyNumber, PyTuple, Python, Result, RuntimeError, compare,
    format, strings,
};

/// A builtin class that `isinstance` can test.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// `bool`.
    Bool,
    /// `int`, which `bool` subclasses.
    Int,
    /// `float`.
    Float,
    /// `complex`.
    Complex,
    /// `str`.
    Str,
    /// `list`.
    List,
    /// `dict`.
    Dict,
    /// `tuple`.
    Tuple,
}

/// A Python value whose kind is checked when it leaves a container.
#[derive(Debug, Clone)]
pub enum Value {
    /// `None`.
    None,
    /// `bool`.
    Bool(bool),
    /// `int`.
    Int(PyInt),
    /// `float`.
    Float(f64),
    /// `complex`.
    Complex(Complex64),
    /// `str`.
    Str(String),
    /// A shared `list`.
    List(PyList),
    /// A shared `dict`.
    Dict(PyDict),
    /// An immutable `tuple`.
    Tuple(PyTuple),
}

macro_rules! conversion {
    ($type:ty, $variant:ident) => {
        impl From<$type> for Value {
            fn from(value: $type) -> Self {
                Self::$variant(value)
            }
        }
    };
}
conversion!(bool, Bool);
conversion!(PyInt, Int);
conversion!(f64, Float);
conversion!(Complex64, Complex);
conversion!(String, Str);
conversion!(PyList, List);
conversion!(PyDict, Dict);
conversion!(PyTuple, Tuple);

impl From<()> for Value {
    fn from((): ()) -> Self {
        Self::None
    }
}

impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::None, Into::into)
    }
}

impl From<PyNumber> for Value {
    fn from(value: PyNumber) -> Self {
        match value {
            PyNumber::Bool(b) => Self::Bool(b),
            PyNumber::Int(n) => Self::Int(n),
            PyNumber::Float(f) => Self::Float(f),
            PyNumber::Complex(z) => Self::Complex(z),
        }
    }
}

macro_rules! unbox {
    ($(#[$doc:meta])* $name:ident, $type:ty, $expected:literal, $variant:ident) => {
        $(#[$doc])*
        ///
        /// # Errors
        /// Raises a type error for any other kind.
        pub fn $name(self) -> Result<$type> {
            match self {
                Self::$variant(value) => Ok(value),
                other => Err(other.mismatch($expected)),
            }
        }
    };
}

impl Value {
    /// The Python type name, as `type(value).__name__` reports it.
    #[must_use]
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::None => "NoneType",
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::Complex(_) => "complex",
            Self::Str(_) => "str",
            Self::List(_) => "list",
            Self::Dict(_) => "dict",
            Self::Tuple(_) => "tuple",
        }
    }

    // ty proved the kind statically, so a mismatch indicates a compiler bug.
    fn mismatch(&self, expected: &str) -> RuntimeError {
        RuntimeError::owned(format!(
            "TypeError: expected {expected}, got {}",
            self.type_name()
        ))
    }

    pub(crate) fn as_number(&self) -> Option<PyNumber> {
        match self {
            Self::Bool(b) => Some(PyNumber::Bool(*b)),
            Self::Int(n) => Some(PyNumber::Int(n.clone())),
            Self::Float(f) => Some(PyNumber::Float(*f)),
            Self::Complex(z) => Some(PyNumber::Complex(*z)),
            Self::None | Self::Str(_) | Self::List(_) | Self::Dict(_) | Self::Tuple(_) => None,
        }
    }

    /// Unbox a number, keeping its Python kind.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    #[inline]
    pub fn number(self) -> Result<PyNumber> {
        match self {
            Self::Bool(b) => Ok(PyNumber::Bool(b)),
            Self::Int(n) => Ok(PyNumber::Int(n)),
            Self::Float(f) => Ok(PyNumber::Float(f)),
            Self::Complex(z) => Ok(PyNumber::Complex(z)),
            other
            @ (Self::None | Self::Str(_) | Self::List(_) | Self::Dict(_) | Self::Tuple(_)) => {
                Err(other.mismatch("a number"))
            }
        }
    }

    unbox!(
        /// Unbox a `bool`.
        boolean,
        bool,
        "bool",
        Bool
    );
    unbox!(
        /// Unbox a `str`.
        string,
        String,
        "str",
        Str
    );
    unbox!(
        /// Unbox a `list` handle.
        list,
        PyList,
        "list",
        List
    );
    unbox!(
        /// Unbox a `dict` handle.
        dict,
        PyDict,
        "dict",
        Dict
    );
    unbox!(
        /// Unbox a `tuple`.
        tuple,
        PyTuple,
        "tuple",
        Tuple
    );

    /// Unbox a value that may be `None`, unboxing anything else with `unbox`.
    ///
    /// # Errors
    /// Raises the type error that `unbox` raises.
    pub fn optional<T>(self, unbox: impl FnOnce(Self) -> Result<T>) -> Result<Option<T>> {
        match self {
            Self::None => Ok(None),
            other => unbox(other).map(Some),
        }
    }

    /// Report whether the value is `None`, as `value is None` does.
    #[must_use]
    pub fn is_none(&self) -> bool {
        matches!(self, Self::None)
    }

    /// Test truthiness as Python's `bool` does: `None`, zero and empty
    /// containers are false.
    #[must_use]
    pub fn truth(&self) -> bool {
        match self {
            Self::None => false,
            Self::Str(s) => !s.is_empty(),
            Self::List(list) => list.len() > 0,
            Self::Dict(dict) => dict.len() > 0,
            Self::Tuple(tuple) => !tuple.values().is_empty(),
            number => number.as_number().is_some_and(|number| number.truth()),
        }
    }

    /// Report whether the value is an instance of any of `classes`, as
    /// `isinstance` does. A `bool` is also an `int`.
    #[must_use]
    pub fn is_instance(&self, classes: &[Class]) -> bool {
        classes.iter().any(|class| {
            matches!(
                (class, self),
                (Class::Bool | Class::Int, Self::Bool(_))
                    | (Class::Int, Self::Int(_))
                    | (Class::Float, Self::Float(_))
                    | (Class::Complex, Self::Complex(_))
                    | (Class::Str, Self::Str(_))
                    | (Class::List, Self::List(_))
                    | (Class::Dict, Self::Dict(_))
                    | (Class::Tuple, Self::Tuple(_))
            )
        })
    }

    /// Unbox `None`.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    pub fn unit(self) -> Result<()> {
        match self {
            Self::None => Ok(()),
            other => Err(other.mismatch("None")),
        }
    }

    /// Unpack exactly `N` elements, as an assignment target does. A dict
    /// yields its keys and a string its characters.
    ///
    /// # Errors
    /// Raises a value error when the length differs from `N`, and a type
    /// error for a value that is not iterable.
    pub fn unpack<const N: usize>(self, python: Python) -> Result<[Value; N]> {
        match self {
            Self::Tuple(tuple) => tuple.unpack(python),
            Self::List(list) => unpack(&list.snapshot(), true, python),
            Self::Dict(dict) => unpack(&dict.keys(), true, python),
            Self::Str(s) => {
                let chars = s.chars().map(|c| Self::Str(c.into())).collect::<Vec<_>>();
                unpack(&chars, false, python)
            }
            other => Err(RuntimeError::owned(format!(
                "TypeError: cannot unpack non-iterable {} object",
                other.type_name()
            ))),
        }
    }

    /// Compare with another value, as Python's `==` does. Numbers compare
    /// across kinds, containers compare by contents, and an element matches
    /// itself before `==` is tried.
    ///
    /// # Errors
    /// Raises `RecursionError` for two distinct containers that contain
    /// themselves.
    pub fn equals(&self, other: &Self) -> Result<bool> {
        compare::equal(self, other)
    }

    /// Format the value as Python's `repr` does.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    pub fn repr(&self) -> Result<String> {
        let mut out = String::new();
        self.write_repr(&mut out, &mut Vec::new())?;
        Ok(out)
    }

    /// Format the value as Python's `str` does.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    pub fn to_str(&self) -> Result<String> {
        match self {
            Self::Str(s) => Ok(s.clone()),
            other => other.repr(),
        }
    }

    /// Format the value as Python's `format(value, spec)` does. `None` and
    /// containers take only an empty spec, which formats them as `str`.
    ///
    /// # Errors
    /// Raises the `ValueError` Python raises for an invalid spec, and a type
    /// error for a nonempty spec on `None` or a container.
    pub fn format(&self, spec: &str, python: Python) -> Result<String> {
        match self {
            Self::Str(s) => format::string(s, spec, python),
            Self::None | Self::List(_) | Self::Dict(_) | Self::Tuple(_) => {
                format::object(self.type_name(), spec)?;
                self.repr()
            }
            Self::Bool(b) => format::boolean(*b, spec, python),
            Self::Int(n) => format::int(n, spec, python),
            Self::Float(f) => format::float(*f, spec, python),
            Self::Complex(z) => format::complex(*z, spec, python),
        }
    }

    // `active` holds the containers being formatted, outermost first.
    pub(crate) fn write_repr(&self, out: &mut String, active: &mut Vec<*const ()>) -> Result<()> {
        match self {
            Self::None => out.push_str("None"),
            Self::Str(s) => out.push_str(&strings::repr(s)),
            Self::List(list) => list.write_repr(out, active)?,
            Self::Dict(dict) => dict.write_repr(out, active)?,
            Self::Tuple(tuple) => tuple.write_repr(out, active)?,
            number => {
                let number = number.as_number().expect("remaining kinds are numeric");
                out.push_str(&number.to_str()?);
            }
        }
        Ok(())
    }
}

// Python 3.14 reports the length of a sized container that has too many values.
pub(crate) fn unpack<const N: usize>(
    values: &[Value],
    sized: bool,
    python: Python,
) -> Result<[Value; N]> {
    let len = values.len();
    if len > N {
        let got = if sized && python >= Python::V3_14 {
            format!(", got {len}")
        } else {
            String::new()
        };
        return Err(RuntimeError::owned(format!(
            "ValueError: too many values to unpack (expected {N}{got})"
        )));
    }
    if len < N {
        return Err(RuntimeError::owned(format!(
            "ValueError: not enough values to unpack (expected {N}, got {len})"
        )));
    }
    Ok(array::from_fn(|i| values[i].clone()))
}

// Write `placeholder` for a container already being formatted, as CPython
// does for a list or dict that contains itself.
pub(crate) fn write_once(
    out: &mut String,
    active: &mut Vec<*const ()>,
    id: *const (),
    placeholder: &str,
    write: impl FnOnce(&mut String, &mut Vec<*const ()>) -> Result<()>,
) -> Result<()> {
    if active.contains(&id) {
        out.push_str(placeholder);
        return Ok(());
    }
    active.push(id);
    let result = write(out, active);
    active.pop();
    result
}

pub(crate) fn write_sequence<'a>(
    out: &mut String,
    active: &mut Vec<*const ()>,
    values: impl IntoIterator<Item = &'a Value>,
) -> Result<usize> {
    let mut count = 0;
    for value in values {
        if count > 0 {
            out.push_str(", ");
        }
        value.write_repr(out, active)?;
        count += 1;
    }
    Ok(count)
}

// Free values whose containers may nest deeply, using a work list instead of
// recursion, as `CPython`'s trashcan does. Each container's `Drop` moves the
// child containers of its last handle here, so dropping the container does
// not recurse. Other children cannot nest, so they drop in place.
pub(crate) fn release(mut pending: Vec<Value>) {
    while let Some(value) = pending.pop() {
        match value {
            Value::List(mut list) => list.take_unique(&mut pending),
            Value::Dict(mut dict) => dict.take_unique(&mut pending),
            Value::Tuple(mut tuple) => tuple.take_unique(&mut pending),
            _ => {}
        }
    }
}

// Move each child that is a container to `out`, leaving `None` in its place.
pub(crate) fn take_containers<'a>(
    values: impl IntoIterator<Item = &'a mut Value>,
    out: &mut Vec<Value>,
) {
    for value in values {
        if matches!(value, Value::List(_) | Value::Dict(_) | Value::Tuple(_)) {
            out.push(mem::replace(value, Value::None));
        }
    }
}

// Normalize a list or tuple index, counting from the end for negative values.
pub(crate) fn position(index: &PyInt, len: usize) -> Option<usize> {
    let n = index.small()?;
    if n < 0 {
        len.checked_sub(usize::try_from(n.unsigned_abs()).ok()?)
    } else {
        usize::try_from(n).ok().filter(|&i| i < len)
    }
}
