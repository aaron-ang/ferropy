//! Kani proofs that small integer operations follow Python's documented rules.
//! See `CONTRIBUTING.md` for how to install and run `cargo kani`.
//!
//! They are a module of the runtime, to reach its private functions, but live
//! outside its sources, which the compiler embeds.
//!
//! ## Proof coverage
//!
//! - Every `i64` operand of `+`, `-`, `*`, `~` and negation, every `i64`
//!   shifted left by 0 to 63, and 2 and -2 to the power 0 to 63: the result is
//!   right, and the operation switches to big integers exactly when it must.
//! - Every pair of `i64` operands of `&`, `|`, `^`, `==` and the order
//!   comparisons, and every `i64` shifted right by any non-negative `i64`.
//! - Every `i64` compared with every big integer that fits in 64 bits and a
//!   sign.
//! - Every pair of `i64` operands of `%` and `divmod`: remainder sign and
//!   size (full quotient + remainder proved for 8-bit operands).
//! - Every pair of `i64` operands of `/`: native division runs only if `f64`
//!   holds both exactly (quotient proved for 8-bit operands).
//! - Every `i64`: conversion to `float`, an index and a C `int`, hash, and
//!   repeat count.
//! - Every `i64` index and every sequence length: selected position.
//! - Every `i64` or omitted search bound (`find`, `index`) and every length:
//!   searched positions.
//! - Every `i64` or omitted slice bound and step, and every length: first
//!   position and emptiness (length and first two positions proved for lengths
//!   up to 255 and `i8` steps).
//! - Every `i64` bound and step of `range`: truth and first three integers
//!   (excluding step `i64::MIN` and negative step with stop `i64::MAX`).
//!
//! ## Known stubbing and solver limits
//!
//! Except in big-integer comparisons, big-integer paths are stubbed out, so
//! proofs do not verify big-integer dispatch or results (including other left
//! shifts/powers and negative-count or zero-divisor errors). Kani times out on
//! full 16-bit remainder rules and `range` length, OOMs on `BigInt + BigInt`,
//! and crashes on `in` for `range`.

#![expect(dead_code, reason = "only the `stub` attributes name the stubs")]

use num_bigint::{BigInt, BigUint, Sign};

use crate::{
    PyInt, PyNumber, Python, Result, Slice, hash, power, range, repeat,
    slice::{self, Indices},
    small_int, value,
};

// The stubs replace the arbitrary-precision path, which CBMC cannot unroll.
// They record the operands and an arbitrary result, so that a proof can tell
// that the operation passed both on. They cannot tell which operation it chose,
// nor stand for a result wider than an `i64`.
static mut PROMOTED: Option<(i64, i64, i64)> = None;

fn promote(a: &PyInt, b: &PyInt) -> PyInt {
    let result = kani::any();
    unsafe { PROMOTED = Some((a.small().unwrap(), b.small().unwrap(), result)) };
    result.into()
}

fn big(a: PyInt, b: PyInt, _: fn(BigInt, BigInt) -> BigInt) -> PyInt {
    promote(&a, &b)
}

fn shift_left_big(a: PyInt, count: &PyInt, _: Python) -> Result<PyInt> {
    Ok(promote(&a, count))
}

fn shift_right_big(a: PyInt, count: &PyInt) -> Result<PyInt> {
    Ok(promote(&a, count))
}

fn modulo_big(a: PyInt, b: PyInt) -> Result<PyInt> {
    Ok(promote(&a, &b))
}

fn divmod_big(a: PyInt, b: PyInt) -> Result<(PyInt, PyInt)> {
    let result = promote(&a, &b);
    Ok((result.clone(), result))
}

fn true_div_big(a: PyInt, b: PyInt) -> Result<f64> {
    promote(&a, &b);
    Ok(kani::any())
}

fn power_big(a: PyInt, b: PyInt, _: Python) -> Result<PyNumber> {
    Ok(promote(&a, &b).into())
}

fn unreached(_: &mut PyInt, _: &PyInt, _: &PyInt) -> Option<PyInt> {
    panic!("the range left its native loop")
}

fn promoted() -> bool {
    unsafe { PROMOTED }.is_some()
}

fn delegates(result: &PyInt, x: i128, y: i128) {
    let (a, b, given) = unsafe { PROMOTED }.expect("the operation needs big integers");
    assert_eq!((i128::from(a), i128::from(b)), (x, y));
    assert_eq!(result.small(), Some(given));
}

// Whether `result`, of an operation on `x` and `y`, is `expected`.
fn exact(result: &PyInt, x: i128, y: i128, expected: i128) {
    if i64::try_from(expected).is_ok() {
        assert!(!promoted());
        assert_eq!(result.small().map(i128::from), Some(expected));
    } else {
        delegates(result, x, y);
    }
}

// Two PyInts of any small value, and those values.
fn pair() -> (PyInt, PyInt, i128, i128) {
    let (a, b): (i64, i64) = (kani::any(), kani::any());
    (a.into(), b.into(), a.into(), b.into())
}

#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(crate::int::big, big)]
fn add_and_subtract() {
    let (a, b, x, y) = pair();
    if kani::any() {
        exact(&(a + b), x, y, x + y);
    } else {
        exact(&(a - b), x, y, x - y);
    }
}

#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(crate::int::big, big)]
fn multiply() {
    let (a, b, x, y) = pair();
    exact(&(a * b), x, y, x * y);
}

// "-x" is `x` negated, and "~x" is "-(x+1)".
#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(crate::int::big, big)]
fn negate_and_invert() {
    let n: i64 = kani::any();
    let x = i128::from(n);
    if kani::any() {
        exact(&-PyInt::from(n), 0, x, -x);
    } else {
        exact(&!PyInt::from(n), x, 0, -(x + 1));
    }
}

// The result is that of "two's complement with an infinite number of sign
// bits", of which the 65th bit and all above it repeat the 64th.
#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(crate::int::big, big)]
fn bitwise() {
    let (a, b, x, y) = pair();
    let (result, rule): (PyInt, fn(bool, bool) -> bool) = match kani::any::<u8>() {
        0 => (a & b, |p, q| p && q),
        1 => (a | b, |p, q| p || q),
        _ => (a ^ b, |p, q| p != q),
    };
    assert!(!promoted());
    let result = i128::from(result.small().unwrap());
    let bit: u32 = kani::any();
    kani::assume(bit < 128);
    let set = |n: i128| n >> bit & 1 == 1;
    assert_eq!(set(result), rule(set(x), set(y)));
}

#[kani::proof]
#[kani::unwind(2)]
fn compare() {
    let (a, b, x, y) = pair();
    assert_eq!(a.cmp(&b), x.cmp(&y));
    assert_eq!(a == b, x == y);
}

// The big integers of one 64-bit digit.
#[kani::proof]
#[kani::unwind(3)]
fn compare_with_big() {
    let (n, magnitude): (i64, u64) = (kani::any(), kani::any());
    let (sign, wide) = if kani::any() {
        (Sign::Minus, -i128::from(magnitude))
    } else {
        (Sign::Plus, i128::from(magnitude))
    };
    kani::assume(i64::try_from(wide).is_err());
    let big = PyInt::from(BigInt::from_biguint(sign, BigUint::from(magnitude)));
    let small = PyInt::from(n);
    assert_eq!(small.cmp(&big), i128::from(n).cmp(&wide));
    assert_eq!(big.cmp(&small), wide.cmp(&i128::from(n)));
    assert!(small != big);
}

// The power 2**n is a one shifted left by n, and (-2)**n is that with the sign
// of an odd or even n.
#[kani::proof]
#[kani::unwind(8)]
#[kani::stub(crate::power::big, power_big)]
fn powers_of_two() {
    let (negative, n): (bool, i64) = (kani::any(), kani::any());
    let base = if negative { -2 } else { 2 };
    let result = power::int(base.into(), n.into(), Python::V3_14).unwrap();
    let PyNumber::Int(result) = result else {
        panic!("an integer power is an integer")
    };
    let (x, count) = (i128::from(base), i128::from(n));
    if (0..64).contains(&n) {
        let magnitude = 1 << n;
        let odd = n % 2 == 1;
        exact(
            &result,
            x,
            count,
            if negative && odd {
                -magnitude
            } else {
                magnitude
            },
        );
    } else {
        // The stubbed path gives the float or the wide result.
        delegates(&result, x, count);
    }
}

// The native division takes only operands that a double holds exactly, so that
// it rounds once.
#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(PyInt::true_div_big, true_div_big)]
fn true_division() {
    let (x, y): (i64, i64) = (kani::any(), kani::any());
    let _ = PyInt::from(x).true_div(y.into()).unwrap();
    let exact = |n: i64| n as f64 as i128 == i128::from(n);
    assert!(promoted() || y != 0 && exact(x) && exact(y));
}

// The quotient of 8-bit operands, with the sign of a zero.
#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(PyInt::true_div_big, true_div_big)]
fn true_division_in_8_bits() {
    let (x, y): (i8, i8) = (kani::any(), kani::any());
    kani::assume(y != 0);
    let (a, b) = (i64::from(x), i64::from(y));
    let result = PyInt::from(a).true_div(b.into()).unwrap();
    assert!(!promoted());
    assert_eq!(result.to_bits(), (f64::from(x) / f64::from(y)).to_bits());
}

// `float(x)` is the nearest double, and of two equally near the one with an even
// significand, which has 53 bits.
#[kani::proof]
#[kani::unwind(2)]
fn float_of_integer() {
    let n: i64 = kani::any();
    let result = PyInt::from(n).float().unwrap();
    assert!(result.fract() == 0.0 && result.is_sign_negative() == (n < 0));
    let distance = (result as i128 - i128::from(n)).abs();
    let bits = i64::BITS - n.unsigned_abs().leading_zeros();
    let spacing = 1_i128 << bits.saturating_sub(f64::MANTISSA_DIGITS);
    let even = result.to_bits() & 1 == 0;
    assert!(2 * distance < spacing || 2 * distance == spacing && even);
}

// The hash is the value modulo the prime 2**61 - 1 with the value's sign, and
// -2 instead of -1.
#[kani::proof]
#[kani::unwind(6)]
fn hash_of_integer() {
    const P: i128 = (1 << 61) - 1;
    let n: i64 = kani::any();
    let x = i128::from(n);
    let hash = i128::from(hash::int(&n.into()));
    // No i64 holds the prime more than four times.
    let residue = |r: i128| {
        let congruent = (0..=4).any(|k| x == r + k * P * x.signum());
        congruent && r.abs() < P && r * x >= 0
    };
    assert!(hash != -1 && (residue(hash) || hash == -2 && residue(-1)));
}

// The remainder has the sign of `y` and a smaller magnitude. The other half of
// the rule, "x == (x//y)*y + (x%y)", exceeds ten minutes even for 16-bit operands.
#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(PyInt::modulo_big, modulo_big)]
fn remainder_sign() {
    let (a, b, x, y) = pair();
    let result = a.modulo(b).unwrap();
    if y == 0 {
        // The stubbed path raises the error.
        delegates(&result, x, y);
        return;
    }
    assert!(!promoted());
    let r = i128::from(result.small().unwrap());
    assert!(if y > 0 {
        0 <= r && r < y
    } else {
        y < r && r <= 0
    });
}

// `divmod` gives a remainder of the same sign and size. A quotient too wide for
// an `i64` takes the stubbed path, as does the error for zero.
#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(PyInt::divmod_big, divmod_big)]
fn divmod_remainder() {
    let (a, b, x, y) = pair();
    let (q, r) = a.divmod(b).unwrap();
    if y == 0 || (x, y) == (i64::MIN.into(), -1) {
        delegates(&q, x, y);
        delegates(&r, x, y);
        return;
    }
    assert!(!promoted());
    let r = i128::from(r.small().unwrap());
    assert!(if y > 0 {
        0 <= r && r < y
    } else {
        y < r && r <= 0
    });
}

// "x == (x//y)*y + (x%y)", which with the remainder's sign and size has one
// solution.
#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(PyInt::divmod_big, divmod_big)]
#[kani::stub(PyInt::modulo_big, modulo_big)]
fn divmod_in_8_bits() {
    let (x, y): (i8, i8) = (kani::any(), kani::any());
    let (x, y) = (i64::from(x), i64::from(y));
    kani::assume(y != 0);
    let (q, r) = PyInt::from(x).divmod(y.into()).unwrap();
    let (q, r) = (q.small().unwrap(), r.small().unwrap());
    let remainder = PyInt::from(x).modulo(y.into()).unwrap();
    assert!(!promoted());
    assert_eq!(remainder.small(), Some(r));
    assert_eq!(q * y + r, x);
    assert!(if y > 0 {
        0 <= r && r < y
    } else {
        y < r && r <= 0
    });
    assert_eq!(small_int::floor_div(x, y), Some(q));
}

// "A left shift by n bits is equivalent to multiplication by pow(2, n)."
#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(PyInt::shift_left_big, shift_left_big)]
fn shift_left() {
    let (a, b, x, count) = pair();
    let result = a.shift_left(&b, Python::V3_14).unwrap();
    if (0..64).contains(&count) {
        exact(&result, x, count, x << count);
    } else {
        // The stubbed path decides the result or the error.
        delegates(&result, x, count);
    }
}

// "A right shift by n bits is equivalent to floor division by pow(2, n)."
#[kani::proof]
#[kani::unwind(2)]
#[kani::stub(PyInt::shift_right_big, shift_right_big)]
fn shift_right() {
    let (a, b, x, count) = pair();
    let result = a.shift_right(&b).unwrap();
    // The stubbed path raises the error for a negative count.
    if count < 0 {
        delegates(&result, x, count);
        return;
    }
    assert!(!promoted());
    let q = i128::from(result.small().unwrap());
    if count < 64 {
        let rest = x - (q << count);
        assert!(0 <= rest && rest < 1 << count);
    } else {
        assert_eq!(q, if x < 0 { -1 } else { 0 });
    }
}

// A negative index counts from the end; anything outside is an IndexError.
#[kani::proof]
#[kani::unwind(2)]
fn index() {
    let (n, len): (i64, usize) = (kani::any(), kani::any());
    kani::assume(isize::try_from(len).is_ok());
    let (wide, length) = (i128::from(n), len as i128);
    let from_start = if wide < 0 { wide + length } else { wide };
    let expected = (0 <= from_start && from_start < length).then_some(from_start);
    let found = value::position(&n.into(), len).map(|i| i as i128);
    assert_eq!(found, expected);
}

// An index and a C `int` hold the values of their types, and nothing else.
#[kani::proof]
#[kani::unwind(2)]
fn conversions() {
    let n: i64 = kani::any();
    let value = PyInt::from(n);
    assert_eq!(value.index().ok().map(|i| i as i64), Some(n));
    let fits = (-(1 << 31)..1 << 31).contains(&n);
    assert_eq!(value.c_int().ok().map(i64::from), fits.then_some(n));
}

// "Values of n less than 0 are treated as 0".
#[kani::proof]
#[kani::unwind(2)]
fn repeat_count() {
    let n: i64 = kani::any();
    let count = repeat::count(&n.into()).unwrap();
    assert_eq!(count as i128, i128::from(n).max(0));
}

fn bound() -> (Option<PyInt>, Option<i128>) {
    let n: Option<i64> = kani::any();
    (n.map(PyInt::from), n.map(i128::from))
}

// Whether `count` is the number of integers `first`, `first + step`, ... that
// come before `end`.
fn counts(count: i128, first: i128, end: i128, step: i128) -> bool {
    let before = |n: i128| if step > 0 { n < end } else { n > end };
    if count == 0 {
        return !before(first);
    }
    count > 0 && before(first + (count - 1) * step) && !before(first + count * step)
}

// "s[i:j:k] is the items with index x = i + n*k such that 0 <= n < (j-i)/k",
// with negative bounds relative to the end and all bounds cut to the sequence.
// Returns the slice's positions with the first and end that this rule gives.
fn slices(step: Option<i64>, len: usize) -> Option<(Indices, i128, i128, i128)> {
    kani::assume(isize::try_from(len).is_ok());
    let length = len as i128;
    let ((lower, i), (upper, j)) = (bound(), bound());
    let k = step.map_or(1, i128::from);
    let Ok(slice) = Slice::new(lower, upper, step.map(PyInt::from)) else {
        assert_eq!(k, 0);
        return None;
    };
    assert_ne!(k, 0);
    let resolve = |n: i128| if n < 0 { n + length } else { n };
    let (low, high) = if k > 0 { (0, length) } else { (-1, length - 1) };
    let (first, last) = if k > 0 { (low, high) } else { (high, low) };
    let begin = i.map_or(first, |n| resolve(n).clamp(low, high));
    let end = j.map_or(last, |n| resolve(n).clamp(low, high));
    Some((slice.indices(len), begin, end, k))
}

// The first position and whether there is one, without the division that
// counts the rest.
#[kani::proof]
#[kani::unwind(2)]
fn slice_start() {
    if let Some((found, begin, end, k)) = slices(kani::any(), kani::any()) {
        assert_eq!(found.first as i128, begin);
        assert_eq!(found.len > 0, if k > 0 { begin < end } else { begin > end });
    }
}

// Any bounds, but a sequence of up to 255 items and a small step.
#[kani::proof]
#[kani::unwind(2)]
fn slice_count_by_8_bits() {
    let step = kani::any::<Option<i8>>().map(i64::from);
    if let Some((found, begin, end, k)) = slices(step, kani::any::<u8>().into()) {
        assert!(counts(found.len as i128, begin, end, k));
    }
}

// The first two positions stay in the sequence, one step apart.
#[kani::proof]
#[kani::unwind(3)]
fn slice_positions_by_8_bits() {
    let step = kani::any::<Option<i8>>().map(i64::from);
    let len: usize = kani::any::<u8>().into();
    if let Some((found, begin, end, k)) = slices(step, len) {
        let mut positions = found.positions();
        let mut expected = begin;
        for _ in 0..2 {
            let more = if k > 0 {
                expected < end
            } else {
                expected > end
            };
            let position = positions.next().map(|i| i as i128);
            assert_eq!(position, more.then_some(expected));
            if !more {
                break;
            }
            assert!((0..len as i128).contains(&expected));
            expected += k;
        }
    }
}

// A position that a bound of a search names: a negative one counts from the
// end, but no further than the start.
fn searched(bound: i128, length: i128) -> i128 {
    if bound < 0 {
        (bound + length).max(0)
    } else {
        bound
    }
}

// `find` and its kind search `s[start:end]`, and find nothing, not even an
// empty string, where the start lies after the end.
#[kani::proof]
#[kani::unwind(2)]
fn search_window() {
    let len: usize = kani::any();
    kani::assume(isize::try_from(len).is_ok());
    let length = len as i128;
    let ((lower, i), (upper, j)) = (bound(), bound());
    let start = i.map_or(0, |n| searched(n, length));
    let end = j.map_or(length, |n| searched(n, length).min(length));
    let window = Slice::new(lower, upper, None).unwrap().window(len);
    let window = window.map(|w| (w.start as i128, w.end as i128));
    assert_eq!(window, (start <= end).then_some((start, end)));
}

// `index(x, start, stop)` looks at the positions of `s[start:stop]`.
#[kani::proof]
#[kani::unwind(2)]
fn search_span() {
    let (len, position): (usize, usize) = (kani::any(), kani::any());
    kani::assume(isize::try_from(len).is_ok() && position < len);
    let (length, at) = (len as i128, position as i128);
    let ((lower, i), (upper, j)) = (bound(), bound());
    let after = i.is_none_or(|n| searched(n, length) <= at);
    let before = j.is_none_or(|n| at < searched(n, length));
    let span = slice::span(lower.as_ref(), upper.as_ref(), len);
    assert_eq!(span.contains(&position), after && before);
}

// A range is false when it is empty.
#[kani::proof]
#[kani::unwind(2)]
fn range_truth() {
    let (start, end, x, stop) = pair();
    let step: i64 = kani::any();
    kani::assume(step != 0);
    let some = if step > 0 { x < stop } else { x > stop };
    assert_eq!(range::range_truth(&start, &end, step), some);
}

// The rules of `range`: "r[i] = start + step*i where i >= 0 and r[i] < stop",
// or "r[i] > stop" for a negative step.
#[kani::proof]
#[kani::unwind(4)]
#[kani::stub(crate::int::big, big)]
#[kani::stub(crate::range::next_big, unreached)]
fn range_items() {
    let (start, end, x, stop) = pair();
    let step: i64 = kani::any();
    // These two cases step through PyInt.
    kani::assume(step != 0 && step != i64::MIN);
    kani::assume(step > 0 || stop != i128::from(i64::MAX));
    let mut items = range(start, end, step);
    let mut expected = x;
    for _ in 0..3 {
        let more = if step > 0 {
            expected < stop
        } else {
            expected > stop
        };
        let item = items.next().map(|n| i128::from(n.small().unwrap()));
        assert_eq!(item, more.then_some(expected));
        if !more {
            break;
        }
        expected += i128::from(step);
    }
    assert!(!promoted());
}
