use num_traits::Zero;

use crate::{
    Complex64, Exception, Function, Instance, Object, PyBytes, PyDict, PyFrozenSet, PyInt, PyList,
    PyNumber, PySet, PyTuple, Value,
};

/// Python truth testing without consuming a value.
pub trait Truth {
    /// Return Python's truth value.
    #[must_use]
    fn truth(&self) -> bool;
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

impl Truth for Exception {
    fn truth(&self) -> bool {
        true
    }
}

impl<T: Truth> Truth for Option<T> {
    fn truth(&self) -> bool {
        self.as_ref().is_some_and(Truth::truth)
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
            Self::Object(_) => true,
            Self::Function(value) => value.truth(),
        }
    }
}
