// Round the ratio once. Converting either operand to f64 first loses bits above 2^53.
fn int_div(a: i64, b: i64) -> f64 {
    assert!(b != 0, "division by zero");
    if a == 0 {
        return 0.0 / b as f64;
    }
    let n = a.unsigned_abs() as u128;
    let d = b.unsigned_abs() as u128;
    let mut exponent = n.ilog2() as i32 - d.ilog2() as i32;
    if (n << (-exponent).max(0)) < (d << exponent.max(0)) {
        exponent -= 1;
    }
    // Scale into [2^52, 2^53) and round halfway cases to even.
    let n = n << (52 - exponent).max(0);
    let d = d << (exponent - 52).max(0);
    let q = n / d;
    let twice_rem = (n % d) * 2;
    let up = twice_rem > d || (twice_rem == d && q % 2 == 1);
    let value = (q + u128::from(up)) as f64 * 2.0_f64.powi(exponent - 52);
    if (a < 0) != (b < 0) { -value } else { value }
}
