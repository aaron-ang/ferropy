//! Python's `hash`. Numbers follow the numeric hash rules of the language
//! reference, so equal numbers of different types hash alike. Other values
//! hash natively, consistently within one run.

use std::{
    hash::{self, BuildHasher, Hash, Hasher},
    slice,
};

use foldhash::fast::{FoldHasher, RandomState};
use num_bigint::Sign;
use num_traits::ToPrimitive;

use crate::{Complex64, PyInt, Python, Value, key::Refusal, python};

// The `sys.hash_info` values of 64-bit builds: `width` less 3 bits, `inf`
// and `imag`.
const BITS: u32 = 61;
const MODULUS: u64 = (1 << BITS) - 1;
const INF: i64 = 314_159;
const IMAG: u64 = 1_000_003;

// Any constant serves `None`.
const NONE: i64 = 0xfca8_6420;

/// Hash a value as Python's `hash` does.
///
/// # Errors
/// Returns the type of the first unhashable object found, which is possibly
/// inside a tuple or slice, or what a `__hash__` raised.
pub(crate) fn hash(value: &Value) -> Result<i64, Refusal> {
    match value {
        Value::Tuple(tuple) => sequence(tuple.values(), 0),
        Value::Slice(_) if python::current() < Python::V3_12 => Err(Refusal::Unhashable("slice")),
        Value::Slice(slice) => sequence(slice.values(), 1),
        _ => single(value),
    }
}

fn single(value: &Value) -> Result<i64, Refusal> {
    Ok(match value {
        Value::None => NONE,
        Value::Bool(b) => i64::from(*b),
        Value::Int(n) => int(n),
        Value::Float(f) => float(*f),
        Value::Complex(z) => complex(*z),
        Value::Str(text) => keyed(text),
        Value::Bytes(bytes) => keyed(bytes.contents()),
        Value::Range(range) => range.hash(),
        Value::FrozenSet(set) => set.hash(),
        Value::Object(object) => object.hash()?,
        Value::Function(function) => {
            let mut state = state();
            function.hash(&mut state);
            signed(state.finish().cast_signed())
        }
        Value::Class(class) => {
            let mut state = state();
            class.hash(&mut state);
            signed(state.finish().cast_signed())
        }
        Value::Coroutine(coroutine) => {
            let mut state = state();
            coroutine.hash(&mut state);
            signed(state.finish().cast_signed())
        }
        Value::AsyncGenerator(generator) => {
            let mut state = state();
            generator.hash(&mut state);
            signed(state.finish().cast_signed())
        }
        Value::Generator(generator) => {
            let mut state = state();
            generator.hash(&mut state);
            signed(state.finish().cast_signed())
        }
        Value::Future(future) => {
            let mut state = state();
            future.hash(&mut state);
            signed(state.finish().cast_signed())
        }
        Value::WeakRef(weak) => weak.hash()?,
        Value::Tuple(tuple) => sequence(tuple.values(), 0)?,
        Value::Slice(_) if python::current() < Python::V3_12 => {
            return Err(Refusal::Unhashable("slice"));
        }
        Value::Slice(slice) => sequence(slice.values(), 1)?,
        Value::List(_) | Value::Dict(_) | Value::Set(_) | Value::DictView(_) => {
            return Err(Refusal::Unhashable(value.type_name()));
        }
    })
}

// Hash text or bytes with SipHash under a key fixed for the thread, as CPython
// does, so input cannot be crafted to collide.
fn keyed(value: &(impl Hash + ?Sized)) -> i64 {
    thread_local! {
        static SIP: hash::RandomState = hash::RandomState::new();
    }
    signed(SIP.with(|sip| sip.hash_one(value)).cast_signed())
}

fn state() -> FoldHasher<'static> {
    thread_local! {
        static STATE: RandomState = RandomState::default();
    }
    STATE.with(BuildHasher::build_hasher)
}

/// Combine the length of a set with the sum of its elements' hashes.
pub(crate) fn combine(len: usize, sum: u64) -> i64 {
    let mut state = state();
    state.write_usize(len);
    state.write_u64(sum);
    signed(state.finish().cast_signed())
}

// Combine the hashes of a tuple's or slice's elements. A heap stack of the
// surrounding sequences keeps deep keys from overflowing.
fn sequence(values: &[Value], tag: u8) -> Result<i64, Refusal> {
    let enter = |values: &[Value], tag: u8| {
        let mut state = state();
        state.write_u8(tag);
        state.write_usize(values.len());
        state
    };
    let mut outer: Vec<(slice::Iter<Value>, FoldHasher)> = Vec::new();
    let (mut items, mut combined) = (values.iter(), enter(values, tag));
    loop {
        match items.next() {
            Some(Value::Tuple(inner)) => {
                outer.push((items, combined));
                (items, combined) = (inner.values().iter(), enter(inner.values(), 0));
            }
            Some(Value::Slice(_)) if python::current() < Python::V3_12 => {
                return Err(Refusal::Unhashable("slice"));
            }
            Some(Value::Slice(inner)) => {
                outer.push((items, combined));
                (items, combined) = (inner.values().iter(), enter(inner.values(), 1));
            }
            Some(item) => combined.write_i64(single(item)?),
            None => {
                let hash = signed(combined.finish().cast_signed());
                let Some(resumed) = outer.pop() else {
                    return Ok(hash);
                };
                (items, combined) = resumed;
                combined.write_i64(hash);
            }
        }
    }
}

/// The hash of an object whose `__hash__` returned `n`. Unlike the hash of an
/// integer, it keeps any value that fits.
pub(crate) fn returned(n: &PyInt) -> i64 {
    n.small().map_or_else(|| int(n), signed)
}

// An integer hashes to its value modulo the modulus, keeping its sign, and
// -1 becomes -2.
#[inline]
pub(crate) fn int(n: &PyInt) -> i64 {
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

/// Python reserves -1 for errors.
pub(crate) fn signed(hash: i64) -> i64 {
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
