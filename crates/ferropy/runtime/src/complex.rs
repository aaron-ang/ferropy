//! Complex arithmetic ported from `CPython`'s `Objects/complexobject.c`.
//!
//! Python 3.14 follows C11 Annex G. It combines a real operand with each
//! component directly and recovers infinities that naive formulas compute as
//! `nan+nanj`. Earlier releases convert real operands to complex first.

use std::fmt;

use crate::{Complex64, Op, Python, Result, RuntimeError, float, identity};

pub(crate) fn display(z: Complex64, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    let component = |value| {
        let text = float::display(value);
        text.strip_suffix(".0")
            .map_or_else(|| text.clone(), str::to_owned)
    };
    if z.re.to_bits() == 0 {
        write!(f, "{}j", component(z.im))
    } else {
        let sign = if z.im.is_sign_negative() && !z.im.is_nan() {
            '-'
        } else {
            '+'
        };
        write!(f, "({}{}{}j)", component(z.re), sign, component(z.im.abs()))
    }
}

fn zero_division(python: Python) -> RuntimeError {
    if python >= Python::V3_14 {
        RuntimeError::ZERO
    } else {
        RuntimeError::COMPLEX_ZERO
    }
}

// Replace an infinite component with a signed one and a finite one with a signed zero.
fn boxed(x: f64) -> f64 {
    (if x.is_infinite() { 1.0f64 } else { 0.0 }).copysign(x)
}

fn nan_to_zero(x: f64) -> f64 {
    if x.is_nan() { 0.0f64.copysign(x) } else { x }
}

fn is_nan(z: Complex64) -> bool {
    z.re.is_nan() && z.im.is_nan()
}

/// Multiply two complex numbers as `python` does. The product is a new object.
#[must_use]
pub fn multiply(z: Complex64, w: Complex64, python: Python) -> Complex64 {
    identity::fresh(product(z, w, python))
}

#[allow(
    clippy::many_single_char_names,
    reason = "mirrors CPython's _Py_c_prod"
)]
fn product(z: Complex64, w: Complex64, python: Python) -> Complex64 {
    let (mut a, mut b, mut c, mut d) = (z.re, z.im, w.re, w.im);
    let (ac, bd, ad, bc) = (a * c, b * d, a * d, b * c);
    let product = Complex64::new(ac - bd, ad + bc);
    if python < Python::V3_14 || !is_nan(product) {
        return product;
    }
    // C11 Annex G.5.1, routine _Cmultd().
    let mut recalc = false;
    if a.is_infinite() || b.is_infinite() {
        (a, b, c, d) = (boxed(a), boxed(b), nan_to_zero(c), nan_to_zero(d));
        recalc = true;
    }
    if c.is_infinite() || d.is_infinite() {
        (a, b, c, d) = (nan_to_zero(a), nan_to_zero(b), boxed(c), boxed(d));
        recalc = true;
    }
    if !recalc && [ac, bd, ad, bc].iter().any(|x| x.is_infinite()) {
        (a, b, c, d) = (
            nan_to_zero(a),
            nan_to_zero(b),
            nan_to_zero(c),
            nan_to_zero(d),
        );
        recalc = true;
    }
    if recalc {
        Complex64::new(
            f64::INFINITY * (a * c - b * d),
            f64::INFINITY * (a * d + b * c),
        )
    } else {
        product
    }
}

// Divide by the larger component first to avoid squaring the denominator.
fn divide(a: Complex64, b: Complex64, python: Python) -> Result<Complex64> {
    let (abs_re, abs_im) = (b.re.abs(), b.im.abs());
    let quotient = if abs_re >= abs_im {
        if abs_re == 0.0 {
            return Err(zero_division(python));
        }
        let ratio = b.im / b.re;
        let denom = b.re + b.im * ratio;
        Complex64::new((a.re + a.im * ratio) / denom, (a.im - a.re * ratio) / denom)
    } else if abs_im >= abs_re {
        let ratio = b.re / b.im;
        let denom = b.re * ratio + b.im;
        Complex64::new((a.re * ratio + a.im) / denom, (a.im * ratio - a.re) / denom)
    } else {
        Complex64::new(f64::NAN, f64::NAN)
    };
    if python < Python::V3_14 || !is_nan(quotient) {
        return Ok(quotient);
    }
    // C11 Annex G.5.2, routine _Cdivd().
    Ok(
        if (a.re.is_infinite() || a.im.is_infinite()) && b.re.is_finite() && b.im.is_finite() {
            let (x, y) = (boxed(a.re), boxed(a.im));
            Complex64::new(
                f64::INFINITY * (x * b.re + y * b.im),
                f64::INFINITY * (y * b.re - x * b.im),
            )
        } else if (abs_re.is_infinite() || abs_im.is_infinite()) && a.is_finite() {
            let (x, y) = (boxed(b.re), boxed(b.im));
            Complex64::new(0.0 * (a.re * x + a.im * y), 0.0 * (a.im * x - a.re * y))
        } else {
            quotient
        },
    )
}

// Python 3.14's `_Py_rc_quot`: `divide` without the dividend's imaginary part.
fn divide_real(a: f64, b: Complex64) -> Result<Complex64> {
    let (abs_re, abs_im) = (b.re.abs(), b.im.abs());
    let quotient = if abs_re >= abs_im {
        if abs_re == 0.0 {
            return Err(RuntimeError::ZERO);
        }
        let ratio = b.im / b.re;
        let denom = b.re + b.im * ratio;
        Complex64::new(a / denom, (-a * ratio) / denom)
    } else if abs_im >= abs_re {
        let ratio = b.re / b.im;
        let denom = b.re * ratio + b.im;
        Complex64::new((a * ratio) / denom, (-a) / denom)
    } else {
        Complex64::new(f64::NAN, f64::NAN)
    };
    Ok(
        if is_nan(quotient) && a.is_finite() && (abs_re.is_infinite() || abs_im.is_infinite()) {
            let (x, y) = (boxed(b.re), boxed(b.im));
            Complex64::new(0.0 * (a * x), 0.0 * (-a * y))
        } else {
            quotient
        },
    )
}

/// Apply `op` to two complex operands.
pub(crate) fn binary(op: Op, a: Complex64, b: Complex64, python: Python) -> Result<Complex64> {
    match op {
        Op::Add => Ok(a + b),
        Op::Sub => Ok(a - b),
        Op::Mul => Ok(product(a, b, python)),
        Op::Div => divide(a, b, python),
        Op::FloorDiv | Op::Mod => Err(RuntimeError::TYPE),
    }
}

/// Apply `op` to a complex and a real operand, in either order.
///
/// Releases before 3.14 widen the real operand to `complex(real, 0.0)` first.
pub(crate) fn mixed(
    op: Op,
    z: Complex64,
    real: f64,
    real_first: bool,
    python: Python,
) -> Result<Complex64> {
    if python < Python::V3_14 {
        let widened = Complex64::new(real, 0.0);
        let (a, b) = if real_first {
            (widened, z)
        } else {
            (z, widened)
        };
        return binary(op, a, b, python);
    }
    match (op, real_first) {
        (Op::Add, _) => Ok(Complex64::new(z.re + real, z.im)),
        (Op::Sub, false) => Ok(Complex64::new(z.re - real, z.im)),
        (Op::Sub, true) => Ok(Complex64::new(real - z.re, -z.im)),
        (Op::Mul, _) => Ok(Complex64::new(z.re * real, z.im * real)),
        (Op::Div, false) if real == 0.0 => Err(RuntimeError::ZERO),
        (Op::Div, false) => Ok(Complex64::new(z.re / real, z.im / real)),
        (Op::Div, true) => divide_real(real, z),
        (Op::FloorDiv | Op::Mod, _) => Err(RuntimeError::TYPE),
    }
}
