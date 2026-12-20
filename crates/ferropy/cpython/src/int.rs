use pyo3::{
    Bound, IntoPyObject as _, PyAny, PyResult, Python,
    basic::CompareOp,
    types::{PyAnyMethods, PyBool, PyInt},
};

use ferropy_runtime::{IntRepr, small_int};

use crate::{float::Float, layout, number};

/// A value that ty types as `int`: a native `i64` computed by native code,
/// or any object, such as a value from Python, a big int, a `bool` or a
/// subclass instance.
///
/// Values from Python stay objects, so an unchanged value keeps its
/// identity. Each operation takes a fast arm when both operands are exact
/// ints that fit in one digit, and otherwise calls the C API function that
/// `CPython`'s bytecode calls, so errors and results are `CPython`'s own.
#[derive(Clone, Debug)]
pub struct Int<'py>(IntRepr<Bound<'py, PyAny>>);

impl From<i64> for Int<'_> {
    #[inline]
    fn from(value: i64) -> Self {
        Self(IntRepr::Small(value))
    }
}

impl<'py> From<Bound<'py, PyAny>> for Int<'py> {
    #[inline]
    fn from(object: Bound<'py, PyAny>) -> Self {
        Self(IntRepr::Other(object))
    }
}

impl<'py> Int<'py> {
    /// The value as an `i64` when the fast arms may use it: a native value,
    /// or an exact `int` with one digit.
    #[inline]
    #[must_use]
    pub fn fast(&self) -> Option<i64> {
        match &self.0 {
            IntRepr::Small(value) => Some(*value),
            IntRepr::Other(object) if object.is_exact_instance_of::<PyInt>() => {
                layout::compact_int(object)
            }
            IntRepr::Other(_) => None,
        }
    }

    /// Whether the value is native, with no object of its own yet.
    #[inline]
    #[must_use]
    pub fn is_native(&self) -> bool {
        matches!(self.0, IntRepr::Small(_))
    }

    /// Whether operations on the value never call Python code: a native
    /// value, or an exact `int` or a `bool`, whose methods are `CPython`'s.
    #[inline]
    #[must_use]
    pub fn exact(&self) -> bool {
        match &self.0 {
            IntRepr::Small(_) => true,
            IntRepr::Other(object) => {
                object.is_exact_instance_of::<PyInt>() || object.is_exact_instance_of::<PyBool>()
            }
        }
    }

    /// The value as an object, boxing a native value.
    #[must_use]
    pub fn to_object(&self, py: Python<'py>) -> Bound<'py, PyAny> {
        match &self.0 {
            IntRepr::Small(value) => value
                .into_pyobject(py)
                .unwrap_or_else(|never| match never {})
                .into_any(),
            IntRepr::Other(object) => object.clone(),
        }
    }

    /// The value as an object that every later use shares: a native value
    /// is boxed once and from then on held as that object, as `CPython`
    /// holds one object for each value a variable names.
    #[inline]
    pub fn share(&mut self, py: Python<'py>) -> Bound<'py, PyAny> {
        if let IntRepr::Small(value) = self.0 {
            self.0 = IntRepr::Other(Self::from(value).into_object(py));
        }
        match &self.0 {
            IntRepr::Other(object) => object.clone(),
            IntRepr::Small(_) => unreachable!("the value was just boxed"),
        }
    }

    /// The value as an object, boxing a native value.
    #[must_use]
    pub fn into_object(self, py: Python<'py>) -> Bound<'py, PyAny> {
        match self.0 {
            IntRepr::Small(value) => value
                .into_pyobject(py)
                .unwrap_or_else(|never| match never {})
                .into_any(),
            IntRepr::Other(object) => object,
        }
    }

    #[cold]
    #[inline(never)]
    fn generic(&self, py: Python<'py>, other: &Self, op: number::Binary<'py>) -> PyResult<Self> {
        op(&self.to_object(py), &other.to_object(py)).map(Self::from)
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
        match &self.0 {
            IntRepr::Small(value) => Ok(*value != 0),
            IntRepr::Other(object) => object.is_truthy(),
        }
    }

    /// `-x`.
    ///
    /// # Errors
    ///
    /// Returns the error that `PyNumber_Negative` raises.
    #[inline]
    pub fn neg(&self, py: Python<'py>) -> PyResult<Self> {
        match self.fast().and_then(i64::checked_neg) {
            Some(value) => Ok(Self::from(value)),
            None => self.unary_generic(py, PyAnyMethods::neg),
        }
    }

    /// `~x`.
    ///
    /// # Errors
    ///
    /// Returns the error that `PyNumber_Invert` raises.
    #[inline]
    pub fn invert(&self, py: Python<'py>) -> PyResult<Self> {
        match self.fast() {
            Some(value) => Ok(Self::from(!value)),
            None => self.unary_generic(py, PyAnyMethods::bitnot),
        }
    }

    #[cold]
    #[inline(never)]
    fn unary_generic(
        &self,
        py: Python<'py>,
        op: fn(&Bound<'py, PyAny>) -> PyResult<Bound<'py, PyAny>>,
    ) -> PyResult<Self> {
        op(&self.to_object(py)).map(Self::from)
    }

    /// `x / y`, which `CPython` rounds once to the nearest double. Values
    /// of at most 53 bits convert exactly, so one division rounds the same.
    ///
    /// # Errors
    ///
    /// Returns the error that `PyNumber_TrueDivide` raises.
    #[inline]
    pub fn true_div(&self, py: Python<'py>, other: &Self) -> PyResult<Float<'py>> {
        if let (Some(x), Some(y)) = (self.fast(), other.fast())
            && let Some(value) = small_int::true_div(x, y)
        {
            return Ok(Float::F(value));
        }
        self.true_div_generic(py, other)
    }

    #[cold]
    #[inline(never)]
    fn true_div_generic(&self, py: Python<'py>, other: &Self) -> PyResult<Float<'py>> {
        self.to_object(py).div(other.to_object(py)).map(Float::Obj)
    }

    /// `x /= y`, which makes a `float` unless a subclass's `__itruediv__`
    /// returns something else.
    ///
    /// # Errors
    ///
    /// Returns the error that `PyNumber_InPlaceTrueDivide` raises.
    #[inline]
    pub fn itrue_div(&self, py: Python<'py>, other: &Self) -> PyResult<Float<'py>> {
        if self.fast().is_some() && other.fast().is_some() {
            return self.true_div(py, other);
        }
        self.itrue_div_generic(py, other)
    }

    #[cold]
    #[inline(never)]
    fn itrue_div_generic(&self, py: Python<'py>, other: &Self) -> PyResult<Float<'py>> {
        number::inplace_true_div(&self.to_object(py), &other.to_object(py)).map(Float::Obj)
    }
}

// The fast arm of each binary operation, or `None` where `CPython` raises,
// overflows i64 or needs a big int.
mod fast {
    pub(super) fn lshift(x: i64, y: i64) -> Option<i64> {
        let y = u32::try_from(y).ok().filter(|&y| y < i64::BITS)?;
        let shifted = x << y;
        (shifted >> y == x).then_some(shifted)
    }

    pub(super) fn rshift(x: i64, y: i64) -> Option<i64> {
        (y >= 0).then(|| x >> y.min(i64::from(i64::BITS) - 1))
    }

    pub(super) fn pow(x: i64, y: i64) -> Option<i64> {
        x.checked_pow(u32::try_from(y).ok()?)
    }

    #[expect(clippy::unnecessary_wraps, reason = "every fast arm has this shape")]
    pub(super) fn bitand(x: i64, y: i64) -> Option<i64> {
        Some(x & y)
    }

    #[expect(clippy::unnecessary_wraps, reason = "every fast arm has this shape")]
    pub(super) fn bitor(x: i64, y: i64) -> Option<i64> {
        Some(x | y)
    }

    #[expect(clippy::unnecessary_wraps, reason = "every fast arm has this shape")]
    pub(super) fn bitxor(x: i64, y: i64) -> Option<i64> {
        Some(x ^ y)
    }
}

macro_rules! binary {
    ($($name:ident $inplace:ident $python:literal: $fast:expr, $generic:path, $inplace_generic:path;)*) => {
        impl<'py> Int<'py> {$(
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
                    return Ok(Self::from(value));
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
                    return Ok(Self::from(value));
                }
                self.generic(py, other, |a, b| $inplace_generic(a, b))
            }
        )*}
    };
}

binary! {
    add iadd "+": i64::checked_add, PyAnyMethods::add, number::inplace_add;
    sub isub "-": i64::checked_sub, PyAnyMethods::sub, number::inplace_sub;
    mul imul "*": i64::checked_mul, PyAnyMethods::mul, number::inplace_mul;
    floor_div ifloor_div "//": small_int::floor_div, PyAnyMethods::floor_div, number::inplace_floor_div;
    rem irem "%": small_int::modulo, PyAnyMethods::rem, number::inplace_rem;
    pow ipow "**": fast::pow, number::pow, number::inplace_pow;
    lshift ilshift "<<": fast::lshift, PyAnyMethods::lshift, number::inplace_lshift;
    rshift irshift ">>": fast::rshift, PyAnyMethods::rshift, number::inplace_rshift;
    bitand ibitand "&": fast::bitand, PyAnyMethods::bitand, number::inplace_and;
    bitor ibitor "|": fast::bitor, PyAnyMethods::bitor, number::inplace_or;
    bitxor ibitxor "^": fast::bitxor, PyAnyMethods::bitxor, number::inplace_xor;
}

macro_rules! compare {
    ($($name:ident $value:ident $python:literal: $op:tt, $generic:path, $compare:ident;)*) => {
        impl<'py> Int<'py> {$(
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

            #[doc = concat!("`x ", $python, " y` as a value, which a subclass's")]
            /// rich comparison may make any object.
            ///
            /// # Errors
            ///
            /// Returns the error that the comparison raises.
            #[inline]
            pub fn $value(&self, py: Python<'py>, other: &Self) -> PyResult<Bound<'py, PyAny>> {
                if let (Some(x), Some(y)) = (self.fast(), other.fast()) {
                    return Ok(PyBool::new(py, x $op y).to_owned().into_any());
                }
                self.to_object(py)
                    .rich_compare(other.to_object(py), CompareOp::$compare)
            }
        )*}
    };
}

compare! {
    lt lt_value "<": <, PyAnyMethods::lt, Lt;
    le le_value "<=": <=, PyAnyMethods::le, Le;
    gt gt_value ">": >, PyAnyMethods::gt, Gt;
    ge ge_value ">=": >=, PyAnyMethods::ge, Ge;
    eq eq_value "==": ==, PyAnyMethods::eq, Eq;
    ne ne_value "!=": !=, PyAnyMethods::ne, Ne;
}
