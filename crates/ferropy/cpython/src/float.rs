use pyo3::{
    Bound, IntoPyObject as _, PyAny, PyResult, Python,
    basic::CompareOp,
    types::{PyAnyMethods, PyBool, PyFloat, PyFloatMethods, PyInt},
};

use crate::{int::Int, number};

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

impl<'py> From<Bound<'py, PyAny>> for Float<'py> {
    #[inline]
    fn from(object: Bound<'py, PyAny>) -> Self {
        Self::Obj(object)
    }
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

    /// Whether the value is native, with no object of its own yet.
    #[inline]
    #[must_use]
    pub fn is_native(&self) -> bool {
        matches!(self, Self::F(_))
    }

    /// Whether operations on the value never call Python code: a native
    /// value, or an exact `float`, `int` or a `bool`, whose methods are
    /// `CPython`'s.
    #[inline]
    #[must_use]
    pub fn exact(&self) -> bool {
        match self {
            Self::F(_) => true,
            Self::Obj(object) => {
                object.is_exact_instance_of::<PyFloat>()
                    || object.is_exact_instance_of::<PyInt>()
                    || object.is_exact_instance_of::<PyBool>()
            }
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

    /// The value as an object that every later use shares: a native value
    /// is boxed once and from then on held as that object, as `CPython`
    /// holds one object for each value a variable names.
    #[inline]
    pub fn share(&mut self, py: Python<'py>) -> Bound<'py, PyAny> {
        if let Self::F(value) = *self {
            *self = Self::Obj(Self::F(value).into_object(py));
        }
        match self {
            Self::Obj(object) => object.clone(),
            Self::F(_) => unreachable!("the value was just boxed"),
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

    /// The value's truth, as `bool(x)`.
    ///
    /// # Errors
    ///
    /// Returns the error that `PyObject_IsTrue` raises.
    #[inline]
    pub fn truthy(&self) -> PyResult<bool> {
        match self {
            Self::F(value) => Ok(*value != 0.0),
            Self::Obj(object) => object.is_truthy(),
        }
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

/// An operand of arithmetic that ty types as `int` or `float`.
pub trait Operand<'py> {
    /// The value as an `f64` when it is a native value or an exact `float`.
    fn float(&self) -> Option<f64>;

    /// The value as the `f64` that arithmetic with a `float` uses: `CPython`
    /// converts an `int` to the nearest double, as Rust converts an `i64`.
    fn double(&self) -> Option<f64>;

    /// The value as an object, boxing a native value.
    fn object(&self, py: Python<'py>) -> Bound<'py, PyAny>;
}

impl<'py> Operand<'py> for Float<'py> {
    #[inline]
    fn float(&self) -> Option<f64> {
        self.fast()
    }

    #[inline]
    fn double(&self) -> Option<f64> {
        self.fast()
    }

    fn object(&self, py: Python<'py>) -> Bound<'py, PyAny> {
        self.to_object(py)
    }
}

impl<'py> Operand<'py> for Int<'py> {
    #[inline]
    fn float(&self) -> Option<f64> {
        None
    }

    #[inline]
    fn double(&self) -> Option<f64> {
        #[expect(clippy::cast_precision_loss, reason = "CPython rounds the same way")]
        self.fast().map(|value| value as f64)
    }

    fn object(&self, py: Python<'py>) -> Bound<'py, PyAny> {
        self.to_object(py)
    }
}

/// The fast arm of arithmetic on an `int` and an operand that ty types as
/// `float`. It applies only when that operand is a `float`: it may hold an
/// `int`, and arithmetic on two `int`s makes an `int`.
#[inline]
fn mixed<'py>(
    x: &impl Operand<'py>,
    y: &impl Operand<'py>,
    fast: fn(f64, f64) -> Option<f64>,
) -> Option<f64> {
    if x.float().is_none() && y.float().is_none() {
        return None;
    }
    fast(x.double()?, y.double()?)
}

macro_rules! binary {
    ($($name:ident $inplace:ident $mixed:ident $inplace_mixed:ident $fast_name:ident $fast_mixed:ident $python:literal: $fast:path, $generic:path, $inplace_generic:path;)*) => {
        impl<'py> Float<'py> {$(
            #[doc = concat!("`x ", $python, " y` and `x ", $python, "= y` where both are")]
            /// exact `float`s and `CPython` raises no error, or `None`.
            #[inline]
            #[must_use]
            pub fn $fast_name(&self, other: &Self) -> Option<Self> {
                let (Some(x), Some(y)) = (self.fast(), other.fast()) else {
                    return None;
                };
                $fast(x, y).map(Self::F)
            }

            #[doc = concat!("`x ", $python, " y` and `x ", $python, "= y` where an operand")]
            /// is an `int`, the other is a `float` and `CPython` raises no
            /// error, or `None`.
            #[inline]
            #[must_use]
            pub fn $fast_mixed(x: &impl Operand<'py>, y: &impl Operand<'py>) -> Option<Self> {
                mixed(x, y, $fast).map(Self::F)
            }

            #[doc = concat!("`x ", $python, " y`.")]
            ///
            /// # Errors
            ///
            /// Returns the error that `CPython`'s C API call raises.
            #[inline]
            pub fn $name(&self, py: Python<'py>, other: &Self) -> PyResult<Self> {
                if let Some(value) = self.$fast_name(other) {
                    return Ok(value);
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
                if let Some(value) = self.$fast_name(other) {
                    return Ok(value);
                }
                self.generic(py, other, |a, b| $inplace_generic(a, b))
            }

            #[doc = concat!("`x ", $python, " y` where an operand is an `int`.")]
            ///
            /// # Errors
            ///
            /// Returns the error that `CPython`'s C API call raises.
            #[inline]
            pub fn $mixed(
                py: Python<'py>,
                x: &impl Operand<'py>,
                y: &impl Operand<'py>,
            ) -> PyResult<Self> {
                if let Some(value) = Self::$fast_mixed(x, y) {
                    return Ok(value);
                }
                $generic(&x.object(py), &y.object(py)).map(Self::Obj)
            }

            #[doc = concat!("`x ", $python, "= y` where an operand is an `int`.")]
            ///
            /// # Errors
            ///
            /// Returns the error that `CPython`'s C API call raises.
            #[inline]
            pub fn $inplace_mixed(
                py: Python<'py>,
                x: &impl Operand<'py>,
                y: &impl Operand<'py>,
            ) -> PyResult<Self> {
                if let Some(value) = Self::$fast_mixed(x, y) {
                    return Ok(value);
                }
                $inplace_generic(&x.object(py), &y.object(py)).map(Self::Obj)
            }
        )*}
    };
}

binary! {
    add iadd add_mixed iadd_mixed fast_add fast_add_mixed "+": fast::add, PyAnyMethods::add, number::inplace_add;
    sub isub sub_mixed isub_mixed fast_sub fast_sub_mixed "-": fast::sub, PyAnyMethods::sub, number::inplace_sub;
    mul imul mul_mixed imul_mixed fast_mul fast_mul_mixed "*": fast::mul, PyAnyMethods::mul, number::inplace_mul;
    true_div itrue_div true_div_mixed itrue_div_mixed fast_true_div fast_true_div_mixed "/": fast::true_div, PyAnyMethods::div, number::inplace_true_div;
    floor_div ifloor_div floor_div_mixed ifloor_div_mixed fast_floor_div fast_floor_div_mixed "//": fast::floor_div, PyAnyMethods::floor_div, number::inplace_floor_div;
    rem irem rem_mixed irem_mixed fast_rem fast_rem_mixed "%": fast::rem, PyAnyMethods::rem, number::inplace_rem;
}

macro_rules! compare {
    ($($name:ident $value:ident $fast_name:ident $python:literal: $op:tt, $generic:path, $compare:ident;)*) => {
        impl<'py> Float<'py> {$(
            #[doc = concat!("`x ", $python, " y` where both are exact `float`s, or `None`.")]
            #[inline]
            #[must_use]
            #[allow(clippy::float_cmp, reason = "Python compares floats exactly")]
            pub fn $fast_name(&self, other: &Self) -> Option<bool> {
                let (Some(x), Some(y)) = (self.fast(), other.fast()) else {
                    return None;
                };
                Some(x $op y)
            }

            #[doc = concat!("`x ", $python, " y` as a condition.")]
            ///
            /// # Errors
            ///
            /// Returns the error that the comparison or its result's truth
            /// test raises.
            #[inline]
            pub fn $name(&self, py: Python<'py>, other: &Self) -> PyResult<bool> {
                if let Some(value) = self.$fast_name(other) {
                    return Ok(value);
                }
                self.compare_generic(py, other, |a, b| $generic(a, b))
            }

            #[doc = concat!("`x ", $python, " y` as a value, which a subclass's")]
            /// rich comparison may make any object.
            ///
            /// # Errors
            ///
            /// Returns the error that the comparison raises.
            #[inline]
            pub fn $value(&self, py: Python<'py>, other: &Self) -> PyResult<Bound<'py, PyAny>> {
                if let Some(value) = self.$fast_name(other) {
                    return Ok(PyBool::new(py, value).to_owned().into_any());
                }
                self.to_object(py)
                    .rich_compare(other.to_object(py), CompareOp::$compare)
            }
        )*}
    };
}

compare! {
    lt lt_value fast_lt "<": <, PyAnyMethods::lt, Lt;
    le le_value fast_le "<=": <=, PyAnyMethods::le, Le;
    gt gt_value fast_gt ">": >, PyAnyMethods::gt, Gt;
    ge ge_value fast_ge ">=": >=, PyAnyMethods::ge, Ge;
    eq eq_value fast_eq "==": ==, PyAnyMethods::eq, Eq;
    ne ne_value fast_ne "!=": !=, PyAnyMethods::ne, Ne;
}
