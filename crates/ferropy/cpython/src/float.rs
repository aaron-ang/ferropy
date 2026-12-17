//! Values that ty types as `float`.

use pyo3::{
    Bound, IntoPyObject as _, PyAny, PyResult, Python,
    types::{PyAnyMethods, PyFloat, PyFloatMethods},
};

use crate::number;

/// A value that ty types as `float`: a native `f64` computed by native
/// code, or any object. ty's `float` admits `int`, so an object may be an
/// `int` too.
///
/// Values from Python stay objects, so an unchanged value keeps its
/// identity. Each operation takes a fast arm when both operands are exact
/// floats, and otherwise calls the C API function that `CPython`'s
/// bytecode calls.
#[derive(Clone, Debug)]
pub enum Float<'py> {
    /// A value that native code computed.
    F(f64),
    /// Any other value.
    Obj(Bound<'py, PyAny>),
}

impl<'py> Float<'py> {
    /// The value as an `f64` when the fast arms may use it: a native value
    /// or an exact `float`.
    #[inline]
    #[must_use]
    pub fn fast(&self) -> Option<f64> {
        match self {
            Self::F(value) => Some(*value),
            Self::Obj(object) => object
                .cast_exact::<PyFloat>()
                .ok()
                .map(PyFloatMethods::value),
        }
    }

    /// The value as an object, boxing a native value.
    #[must_use]
    pub fn to_object(&self, py: Python<'py>) -> Bound<'py, PyAny> {
        match self {
            Self::F(value) => value
                .into_pyobject(py)
                .unwrap_or_else(|never| match never {})
                .into_any(),
            Self::Obj(object) => object.clone(),
        }
    }

    /// The value as an object, boxing a native value.
    #[must_use]
    pub fn into_object(self, py: Python<'py>) -> Bound<'py, PyAny> {
        match self {
            Self::F(value) => value
                .into_pyobject(py)
                .unwrap_or_else(|never| match never {})
                .into_any(),
            Self::Obj(object) => object,
        }
    }

    #[cold]
    #[inline(never)]
    fn generic(&self, py: Python<'py>, other: &Self, op: number::Binary<'py>) -> PyResult<Self> {
        op(&self.to_object(py), &other.to_object(py)).map(Self::Obj)
    }

    #[cold]
    #[inline(never)]
    fn compare_generic(
        &self,
        py: Python<'py>,
        other: &Self,
        op: number::Compare<'py>,
    ) -> PyResult<bool> {
        op(&self.to_object(py), &other.to_object(py))
    }

    /// `-x`.
    ///
    /// # Errors
    ///
    /// Returns the error that `PyNumber_Negative` raises.
    #[inline]
    pub fn neg(&self, py: Python<'py>) -> PyResult<Self> {
        match self.fast() {
            Some(value) => Ok(Self::F(-value)),
            None => self.neg_generic(py),
        }
    }

    #[cold]
    #[inline(never)]
    fn neg_generic(&self, py: Python<'py>) -> PyResult<Self> {
        self.to_object(py).neg().map(Self::Obj)
    }
}

// The fast arm of each binary operation, or `None` where `CPython` raises.
mod fast {
    #[expect(clippy::unnecessary_wraps, reason = "every fast arm has this shape")]
    pub(super) fn add(x: f64, y: f64) -> Option<f64> {
        Some(x + y)
    }

    #[expect(clippy::unnecessary_wraps, reason = "every fast arm has this shape")]
    pub(super) fn sub(x: f64, y: f64) -> Option<f64> {
        Some(x - y)
    }

    #[expect(clippy::unnecessary_wraps, reason = "every fast arm has this shape")]
    pub(super) fn mul(x: f64, y: f64) -> Option<f64> {
        Some(x * y)
    }

    pub(super) fn true_div(x: f64, y: f64) -> Option<f64> {
        (y != 0.0).then(|| x / y)
    }

    // `_float_div_mod` in `floatobject.c`.
    fn div_mod(x: f64, y: f64) -> Option<(f64, f64)> {
        if y == 0.0 {
            return None;
        }
        let mut rem = x % y;
        let mut div = (x - rem) / y;
        if rem == 0.0 {
            rem = 0.0_f64.copysign(y);
        } else if (y < 0.0) != (rem < 0.0) {
            rem += y;
            div -= 1.0;
        }
        let floor_div = if div == 0.0 {
            0.0_f64.copysign(x / y)
        } else {
            let floor = div.floor();
            if div - floor > 0.5 {
                floor + 1.0
            } else {
                floor
            }
        };
        Some((floor_div, rem))
    }

    pub(super) fn floor_div(x: f64, y: f64) -> Option<f64> {
        div_mod(x, y).map(|(div, _)| div)
    }

    pub(super) fn rem(x: f64, y: f64) -> Option<f64> {
        div_mod(x, y).map(|(_, rem)| rem)
    }
}

macro_rules! binary {
    ($($name:ident $inplace:ident $python:literal: $fast:path, $generic:path, $inplace_generic:path;)*) => {
        impl<'py> Float<'py> {$(
            #[doc = concat!("`x ", $python, " y`.")]
            ///
            /// # Errors
            ///
            /// Returns the error that `CPython`'s C API call raises.
            #[inline]
            pub fn $name(&self, py: Python<'py>, other: &Self) -> PyResult<Self> {
                if let (Some(x), Some(y)) = (self.fast(), other.fast())
                    && let Some(value) = $fast(x, y)
                {
                    return Ok(Self::F(value));
                }
                self.generic(py, other, |a, b| $generic(a, b))
            }

            #[doc = concat!("`x ", $python, "= y`.")]
            ///
            /// # Errors
            ///
            /// Returns the error that `CPython`'s C API call raises.
            #[inline]
            pub fn $inplace(&self, py: Python<'py>, other: &Self) -> PyResult<Self> {
                if let (Some(x), Some(y)) = (self.fast(), other.fast())
                    && let Some(value) = $fast(x, y)
                {
                    return Ok(Self::F(value));
                }
                self.generic(py, other, |a, b| $inplace_generic(a, b))
            }
        )*}
    };
}

binary! {
    add iadd "+": fast::add, PyAnyMethods::add, number::inplace_add;
    sub isub "-": fast::sub, PyAnyMethods::sub, number::inplace_sub;
    mul imul "*": fast::mul, PyAnyMethods::mul, number::inplace_mul;
    true_div itrue_div "/": fast::true_div, PyAnyMethods::div, number::inplace_true_div;
    floor_div ifloor_div "//": fast::floor_div, PyAnyMethods::floor_div, number::inplace_floor_div;
    rem irem "%": fast::rem, PyAnyMethods::rem, number::inplace_rem;
}

macro_rules! compare {
    ($($name:ident $python:literal: $op:tt, $generic:path;)*) => {
        impl<'py> Float<'py> {$(
            #[doc = concat!("`x ", $python, " y` as a condition.")]
            ///
            /// # Errors
            ///
            /// Returns the error that the comparison or its result's truth
            /// test raises.
            #[inline]
            pub fn $name(&self, py: Python<'py>, other: &Self) -> PyResult<bool> {
                if let (Some(x), Some(y)) = (self.fast(), other.fast()) {
                    return Ok(x $op y);
                }
                self.compare_generic(py, other, |a, b| $generic(a, b))
            }
        )*}
    };
}

compare! {
    lt "<": <, PyAnyMethods::lt;
    le "<=": <=, PyAnyMethods::le;
    gt ">": >, PyAnyMethods::gt;
    ge ">=": >=, PyAnyMethods::ge;
    eq "==": ==, PyAnyMethods::eq;
    ne "!=": !=, PyAnyMethods::ne;
}
