//! Python's `hash`. Numbers follow the numeric hash rules of the language
//! reference, so equal numbers of different types hash alike. Other values
//! hash natively, consistently within one run.

use num_bigint::Sign;
use num_traits::ToPrimitive;

use crate::{
    Complex64, PyInt, Value,
    key::{Key, Unhashable},
};

// The `sys.hash_info` values of 64-bit builds: `width` less 3 bits, `inf`
// and `imag`.
const BITS: u32 = 61;
const MODULUS: u64 = (1 << BITS) - 1;
const INF: i64 = 314_159;
const IMAG: u64 = 1_000_003;

/// Hash a value as Python's `hash` does.
///
/// # Errors
/// Returns the type of the first unhashable object found: a list, dict or
/// set, possibly inside a tuple.
pub(crate) fn hash(value: &Value) -> Result<i64, Unhashable> {
    Ok(match value {
        Value::Bool(b) => i64::from(*b),
        Value::Int(n) => int(n),
        Value::Float(f) => float(*f),
        Value::Complex(z) => complex(*z),
        other => signed(Key::checked(other.clone())?.shared_hash().cast_signed()),
    })
}

// An integer hashes to its value modulo the modulus, keeping its sign, and
// -1 becomes -2.
fn int(n: &PyInt) -> i64 {
    let (negative, residue) = if let Some(small) = n.small() {
        (small < 0, small.unsigned_abs() % MODULUS)
    } else {
        let big = n.big().expect("an integer is small or big");
        let residue = (big.magnitude() % MODULUS)
            .to_u64()
            .expect("a residue is below the modulus");
        (big.sign() == Sign::Minus, residue)
    };
    let hash = i64::try_from(residue).expect("the modulus fits in i64");
    signed(if negative { -hash } else { hash })
}

fn signed(hash: i64) -> i64 {
    if hash == -1 { -2 } else { hash }
}

// A finite float hashes as the equal rational, through CPython's
// _Py_HashDouble, which computes it without big integers. A NaN hashes by
// identity, which its bits stand in for.
fn float(value: f64) -> i64 {
    if value.is_infinite() {
        return if value > 0.0 { INF } else { -INF };
    }
    if value.is_nan() {
        return signed(value.to_bits().cast_signed());
    }
    let (mut mantissa, mut exponent) = libm::frexp(value);
    let sign: u64 = if mantissa < 0.0 {
        mantissa = -mantissa;
        u64::MAX
    } else {
        1
    };
    let mut hash: u64 = 0;
    while mantissa != 0.0 {
        hash = ((hash << 28) & MODULUS) | hash >> (BITS - 28);
        mantissa *= 268_435_456.0;
        exponent -= 28;
        // The integer part has at most 28 bits.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let digits = mantissa as u64;
        #[allow(clippy::cast_precision_loss)]
        let whole = digits as f64;
        mantissa -= whole;
        hash += digits;
        if hash >= MODULUS {
            hash -= MODULUS;
        }
    }
    let bits = i32::try_from(BITS).expect("61 fits in i32");
    let exponent = if exponent >= 0 {
        exponent % bits
    } else {
        bits - 1 - ((-1 - exponent) % bits)
    };
    let exponent = u32::try_from(exponent).expect("a reduced exponent is nonnegative");
    hash = ((hash << exponent) & MODULUS) | hash >> (BITS - exponent);
    signed(hash.wrapping_mul(sign).cast_signed())
}

fn complex(z: Complex64) -> i64 {
    let real = float(z.re).cast_unsigned();
    let imag = float(z.im).cast_unsigned();
    signed(real.wrapping_add(IMAG.wrapping_mul(imag)).cast_signed())
}

#[cfg(test)]
mod tests;
