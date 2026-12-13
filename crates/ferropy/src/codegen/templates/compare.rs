// Preserve low integer bits when the float lies beyond the exact integer range of f64.
fn compare(i: i64, f: f64) -> Option<std::cmp::Ordering> {
    if f.abs() < 9007199254740992.0 || f.is_nan() {
        (i as f64).partial_cmp(&f)
    } else {
        (i as i128).partial_cmp(&(f as i128))
    }
}
