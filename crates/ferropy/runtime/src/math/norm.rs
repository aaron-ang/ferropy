//! The Euclidean norm functions, `hypot` and `dist`, which scale their
//! coordinates and sum them with extra precision, as `CPython` 3.14 does.

use crate::conversion::Real;
use crate::{Result, Source, Value, identity, raise};

use super::{
    bits::{scale, split},
    sums::{dl_fast_sum, dl_mul},
};

/// `math.hypot`: the length of the vector of `coordinates`.
///
/// # Errors
///
/// Never fails for numbers.
pub fn hypot(coordinates: &[f64]) -> Result<f64> {
    let mut magnitudes: Vec<f64> = coordinates.iter().map(|x| x.abs()).collect();
    Ok(identity::fresh(norm(&mut magnitudes)))
}

/// `math.dist`: the Euclidean distance between two points, which are sequences
/// of coordinates of the same length.
///
/// # Errors
///
/// Raises `ValueError` when the points differ in length, `TypeError` for a
/// coordinate that is not real, and what iteration and conversion raise.
pub fn dist(p: Source, q: Source) -> Result<f64> {
    let p: Vec<Value> = p.start()?.collect::<Result<_>>()?;
    let q: Vec<Value> = q.start()?.collect::<Result<_>>()?;
    if p.len() != q.len() {
        return Err(raise!(
            ValueError,
            "both points must have the same number of dimensions"
        ));
    }
    let mut differences = Vec::with_capacity(p.len());
    for (a, b) in p.iter().zip(&q) {
        let a = Real::real(a)?;
        let b = Real::real(b)?;
        differences.push((a - b).abs());
    }
    Ok(identity::fresh(norm(&mut differences)))
}

// The norm of non-negative values, given as a vector that may be rescaled.
// NaN, which is not `>` any value, is never the maximum.
fn norm(vector: &mut [f64]) -> f64 {
    let mut max = 0.0_f64;
    let mut found_nan = false;
    for &x in vector.iter() {
        found_nan |= x.is_nan();
        if x > max {
            max = x;
        }
    }
    vector_norm(vector, max, found_nan)
}

// `vector_norm` of `CPython`: scale by a power of two so that the largest
// magnitude is in [0.5, 1), sum the squares with extra precision, and correct
// the root once.
fn vector_norm(vector: &mut [f64], max: f64, found_nan: bool) -> f64 {
    if max.is_infinite() {
        return max;
    }
    if found_nan {
        return f64::NAN;
    }
    if max == 0.0 || vector.len() <= 1 {
        return max;
    }
    let (_, max_exponent) = split(max);
    if max_exponent < -1023 {
        // Subnormal magnitudes are scaled into the normal range first.
        for x in vector.iter_mut() {
            *x /= f64::MIN_POSITIVE;
        }
        return f64::MIN_POSITIVE * vector_norm(vector, max / f64::MIN_POSITIVE, found_nan);
    }
    let factor = scale(1.0, -max_exponent);
    let mut csum = 1.0;
    let mut frac1 = 0.0;
    let mut frac2 = 0.0;
    for &x in vector.iter() {
        let x = x * factor;
        let (square, square_low) = dl_mul(x, x);
        let (sum, sum_low) = dl_fast_sum(csum, square);
        csum = sum;
        frac1 += square_low;
        frac2 += sum_low;
    }
    let mut h = (csum - 1.0 + (frac1 + frac2)).sqrt();
    let (square, square_low) = dl_mul(-h, h);
    let (sum, sum_low) = dl_fast_sum(csum, square);
    csum = sum;
    frac1 += square_low;
    frac2 += sum_low;
    let correction = csum - 1.0 + (frac1 + frac2);
    h += correction / (2.0 * h);
    h / factor
}

#[cfg(test)]
mod tests;
