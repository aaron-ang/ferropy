//! Numbers that a function takes as a `float` or an integer argument, read as
//! `CPython`'s `PyFloat_AsDouble` and `PyNumber_Index` read them.

use crate::{PyInt, PyNumber, Result, Value, object, raise};

/// A value that converts to a `float` argument, or to an integer where the
/// function takes one.
pub trait Real {
    /// The value as a binary64 number. A `float` is itself. Any other value
    /// converts through its `__float__`, and then through its `__index__`.
    ///
    /// # Errors
    ///
    /// Raises `TypeError` for a value that is neither, `OverflowError` for an
    /// integer too large for a float, and what the methods raise.
    fn real(&self) -> Result<f64>;

    /// The value as an integer, through its `__index__` for an object, or
    /// `None` for a value that is not an integer and has no `__index__`.
    ///
    /// # Errors
    ///
    /// Raises what `__index__` raises.
    fn index(&self) -> Result<Option<PyInt>>;

    /// The name of the value's class.
    fn class(&self) -> &'static str;

    /// The value as an integer, as [`Real::index`] converts it.
    ///
    /// # Errors
    ///
    /// Raises `TypeError` for a value that does not convert, and what
    /// `__index__` raises.
    fn whole(&self) -> Result<PyInt> {
        match self.index()? {
            Some(n) => Ok(n),
            None => object::no_index(self.class()),
        }
    }

    /// The value of an `int` or a `bool` itself, without calling a method, or
    /// `None` for any other value.
    fn int(&self) -> Option<PyInt>;
}

fn not_real(class: &str) -> crate::Exception {
    raise!(TypeError, "must be real number, not {class}")
}

impl Real for f64 {
    fn real(&self) -> Result<f64> {
        Ok(*self)
    }

    fn index(&self) -> Result<Option<PyInt>> {
        Ok(None)
    }

    fn class(&self) -> &'static str {
        "float"
    }

    fn int(&self) -> Option<PyInt> {
        None
    }
}

impl Real for bool {
    fn real(&self) -> Result<f64> {
        Ok(f64::from(*self))
    }

    fn index(&self) -> Result<Option<PyInt>> {
        Ok(self.int())
    }

    fn class(&self) -> &'static str {
        "bool"
    }

    fn int(&self) -> Option<PyInt> {
        Some(PyInt::from(i64::from(*self)))
    }
}

impl Real for PyInt {
    fn real(&self) -> Result<f64> {
        self.float()
    }

    fn index(&self) -> Result<Option<PyInt>> {
        Ok(self.int())
    }

    fn class(&self) -> &'static str {
        "int"
    }

    fn int(&self) -> Option<PyInt> {
        Some(self.clone())
    }
}

impl Real for PyNumber {
    fn real(&self) -> Result<f64> {
        match self {
            Self::Complex(_) => Err(not_real("complex")),
            other => other.float(),
        }
    }

    fn index(&self) -> Result<Option<PyInt>> {
        Ok(self.int())
    }

    fn class(&self) -> &'static str {
        match self {
            Self::Bool(_) => "bool",
            Self::Int(_) => "int",
            Self::Float(_) => "float",
            Self::Complex(_) => "complex",
        }
    }

    fn int(&self) -> Option<PyInt> {
        match self {
            Self::Bool(b) => Some(PyInt::from(i64::from(*b))),
            Self::Int(n) => Some(n.clone()),
            Self::Float(_) | Self::Complex(_) => None,
        }
    }
}

impl Real for Value {
    fn real(&self) -> Result<f64> {
        match self {
            Self::Bool(b) => Ok(f64::from(*b)),
            Self::Int(n) => n.real(),
            Self::Float(f) => Ok(*f),
            Self::Object(object) => {
                if let Some(number) = object.float()? {
                    return object::float_result(number)?.float();
                }
                match object.index()? {
                    Some(n) => n.real(),
                    None => Err(not_real(object.class().name)),
                }
            }
            other => Err(not_real(other.type_name())),
        }
    }

    fn index(&self) -> Result<Option<PyInt>> {
        match self {
            Self::Object(object) => object.index(),
            other => Ok(other.int()),
        }
    }

    fn class(&self) -> &'static str {
        self.type_name()
    }

    fn int(&self) -> Option<PyInt> {
        match self {
            Self::Bool(b) => Some(PyInt::from(i64::from(*b))),
            Self::Int(n) => Some(n.clone()),
            _ => None,
        }
    }
}

/// The integer of an argument that a function takes as an integer. Only an
/// `int` or a `bool` gives one, and no other value converts.
///
/// # Errors
///
/// Raises `TypeError` for any other value, without calling its methods.
pub fn exact_int(value: &Value) -> Result<PyInt> {
    match value.int() {
        Some(n) => Ok(n),
        None => Err(raise!(
            TypeError,
            "'{}' object cannot be interpreted as an integer",
            value.type_name()
        )),
    }
}

/// The integer of an optional argument that is a whole number, where a
/// missing argument or `None` is `None`.
///
/// # Errors
///
/// Raises what [`Real::whole`] raises for any other value.
pub fn optional_whole(value: Option<&Value>) -> Result<Option<PyInt>> {
    match value {
        Some(value) if !value.is_none() => value.whole().map(Some),
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests;
