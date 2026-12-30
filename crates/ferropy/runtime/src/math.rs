//! The `math` module: floating-point and integer functions with the
//! argument checks, special values and exceptions of `CPython`.

mod bits;
mod elementary;
mod integers;
mod norm;
mod rounding;
mod sums;

use std::f64::consts;

use crate::{Result, identity};

pub use bits::{
    fmax, fmin, frexp, isclose, isfinite, isinf, isnan, isnormal, issubnormal, ldexp, modf,
    nextafter, signbit, ulp,
};
pub use elementary::{
    acos, acosh, asin, asinh, atan, atan2, atanh, cbrt, copysign, cos, cosh, degrees, erf, erfc,
    exp, exp2, expm1, fabs, fma, fmod, gamma, lgamma, log, log1p, log2, log10, pow, radians,
    remainder, sin, sinh, sqrt, tan, tanh,
};
pub use integers::{comb, factorial, gcd, isqrt, lcm, perm};
pub use norm::{dist, hypot};
pub use rounding::{ceil, ceil_value, floor, floor_value, trunc, trunc_value};
pub use sums::{fsum, prod, sumprod};

/// `math.pi`.
pub const PI: f64 = consts::PI;
/// `math.e`.
pub const E: f64 = consts::E;
/// `math.tau`.
pub const TAU: f64 = consts::TAU;
/// `math.inf`.
pub const INF: f64 = f64::INFINITY;

/// `math.nan`. Each call to the module attribute gives a NaN with the same
/// identity, which `is` comparisons observe.
///
/// # Errors
///
/// Never fails.
pub fn nan() -> Result<f64> {
    Ok(identity::nan())
}
