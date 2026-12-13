//! Tagged Python values stored in containers.

use std::{array, cell::RefCell};

use crate::{
    Complex64, PyDict, PyInt, PyList, PyNumber, PyTuple, Python, Result, RuntimeError, strings,
};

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
            _ => None,
        }
    }

    /// Unbox a number, keeping its Python kind.
    ///
    /// # Errors
    /// Raises a type error for any other kind.
    pub fn number(self) -> Result<PyNumber> {
        self.as_number().ok_or_else(|| self.mismatch("a number"))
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

    /// Format the value as Python's `repr` does.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    pub fn repr(&self) -> Result<String> {
        let mut out = String::new();
        self.write_repr(&mut out)?;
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

    pub(crate) fn write_repr(&self, out: &mut String) -> Result<()> {
        match self {
            Self::None => out.push_str("None"),
            Self::Str(s) => out.push_str(&strings::repr(s)),
            Self::List(list) => list.write_repr(out)?,
            Self::Dict(dict) => dict.write_repr(out)?,
            Self::Tuple(tuple) => tuple.write_repr(out)?,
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

thread_local! {
    static REPRS: RefCell<Vec<*const ()>> = const { RefCell::new(Vec::new()) };
}

// Write `placeholder` for a container already being formatted, as CPython
// does for a list or dict that contains itself.
pub(crate) fn write_once(
    out: &mut String,
    id: *const (),
    placeholder: &str,
    write: impl FnOnce(&mut String) -> Result<()>,
) -> Result<()> {
    let entered = REPRS.with_borrow_mut(|active| {
        let entered = !active.contains(&id);
        if entered {
            active.push(id);
        }
        entered
    });
    if !entered {
        out.push_str(placeholder);
        return Ok(());
    }
    let result = write(out);
    REPRS.with_borrow_mut(Vec::pop);
    result
}

pub(crate) fn write_sequence<'a>(
    out: &mut String,
    values: impl IntoIterator<Item = &'a Value>,
) -> Result<usize> {
    let mut count = 0;
    for value in values {
        if count > 0 {
            out.push_str(", ");
        }
        value.write_repr(out)?;
        count += 1;
    }
    Ok(count)
}

/// Python `==`: numbers compare across kinds and containers compare by contents.
impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::None, Self::None) => true,
            (Self::Str(a), Self::Str(b)) => a == b,
            (Self::List(a), Self::List(b)) => a == b,
            (Self::Dict(a), Self::Dict(b)) => a == b,
            (Self::Tuple(a), Self::Tuple(b)) => a == b,
            _ => match (self.as_number(), other.as_number()) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            },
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
