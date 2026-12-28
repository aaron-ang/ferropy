use super::{float, float_bytes, int, int_bytes};
use crate::{PyBytes, PyInt};

fn parsed(text: &str, base: i64) -> Option<String> {
    int(text, &PyInt::from(base)).ok().map(|n| n.to_string())
}

#[test]
fn decimal_text_strips_whitespace_and_one_sign() {
    assert_eq!(parsed(" 42 ", 10).as_deref(), Some("42"));
    assert_eq!(parsed("+7", 10).as_deref(), Some("7"));
    assert_eq!(parsed("-0", 10).as_deref(), Some("0"));
    assert_eq!(parsed("+-5", 10), None);
    assert_eq!(parsed("-+5", 10), None);
    assert_eq!(parsed("++5", 10), None);
    assert_eq!(parsed("- 5", 10), None);
    assert_eq!(parsed("\u{200b}1", 10), None);
    assert_eq!(parsed("\x1c1", 10), None);
}

#[test]
fn underscores_stand_between_digits() {
    assert_eq!(parsed("1_0_0", 10).as_deref(), Some("100"));
    assert_eq!(parsed("1__0", 10), None);
    assert_eq!(parsed("_1", 10), None);
    assert_eq!(parsed("1_", 10), None);
}

#[test]
fn unicode_decimal_digits_read_in_str() {
    assert_eq!(parsed("\u{661}\u{665}", 10).as_deref(), Some("15"));
    assert_eq!(parsed("\u{ff11}", 10).as_deref(), Some("1"));
}

#[test]
fn bases_and_prefixes() {
    assert_eq!(parsed("0b1", 16).as_deref(), Some("177"));
    assert_eq!(parsed("0x_1f", 16).as_deref(), Some("31"));
    assert_eq!(parsed("0o17", 0).as_deref(), Some("15"));
    assert_eq!(parsed("010", 0), None);
    assert_eq!(parsed("00", 0).as_deref(), Some("0"));
    assert_eq!(parsed("0_0", 0).as_deref(), Some("0"));
    assert_eq!(parsed("zz", 36).as_deref(), Some("1295"));
    assert_eq!(parsed("1", 1), None);
    assert_eq!(parsed("1", 37), None);
    for text in ["0x", "0x-1", "0x+1", "0x__1", "0_x1"] {
        assert_eq!(parsed(text, 16), None, "{text:?}");
    }
}

#[test]
fn decimal_digits_are_limited_but_powers_of_two_are_not() {
    let long = "1".repeat(4301);
    assert_eq!(parsed(&long, 10), None);
    assert_eq!(parsed(&"1".repeat(4300), 10).map(|n| n.len()), Some(4300));
    assert_eq!(parsed(&format!("{}1", "0".repeat(4300)), 10), None);
    assert!(parsed(&long, 2).is_some());
    assert!(parsed(&"f".repeat(4301), 16).is_some());
}

#[test]
fn bytes_use_ascii_whitespace_and_digits() {
    let parse = |data: &[u8]| {
        int_bytes(&PyBytes::new(data), &PyInt::from(10))
            .ok()
            .map(|n| n.to_string())
    };
    assert_eq!(parse(b"\t7\n").as_deref(), Some("7"));
    assert_eq!(parse(b"\x1c1"), None);
    assert_eq!(parse("\u{661}".as_bytes()), None);
}

fn parsed_float(text: &str) -> Option<f64> {
    float(text).ok()
}

#[test]
fn float_text_reads_signs_points_and_exponents() {
    assert_eq!(parsed_float(".5"), Some(0.5));
    assert_eq!(parsed_float("5."), Some(5.0));
    assert_eq!(parsed_float("1.e5"), Some(1e5));
    assert_eq!(parsed_float("+.5"), Some(0.5));
    assert_eq!(parsed_float("1E+5"), Some(1e5));
    assert_eq!(parsed_float("1e400"), Some(f64::INFINITY));
    assert_eq!(
        parsed_float("-0.0").map(f64::to_bits),
        Some((-0.0_f64).to_bits())
    );
    assert_eq!(parsed_float(" 2.5 "), Some(2.5));
}

#[test]
fn float_text_reads_special_values_in_any_case() {
    assert!(parsed_float("nan").is_some_and(f64::is_nan));
    assert!(parsed_float("-nan").is_some_and(f64::is_nan));
    assert_eq!(parsed_float("inf"), Some(f64::INFINITY));
    assert_eq!(parsed_float("-Infinity"), Some(f64::NEG_INFINITY));
}

#[test]
fn float_underscores_stand_between_digits() {
    assert_eq!(parsed_float("1_0.5"), Some(10.5));
    assert_eq!(parsed_float("1_0.0_1"), Some(10.01));
    assert_eq!(parsed_float("1e1_0"), Some(1e10));
    assert_eq!(parsed_float("1_e5"), None);
    assert_eq!(parsed_float("1e_5"), None);
    assert_eq!(parsed_float("1__0"), None);
}

#[test]
fn float_rejects_text_that_is_not_a_number() {
    for text in ["", "+", ".", "e5", "1 2", "0x10", "1\u{0}", "--1", "nan(1)"] {
        assert_eq!(parsed_float(text), None, "{text:?}");
    }
}

#[test]
fn float_bytes_read_ascii_whitespace_and_digits() {
    let bytes = |text: &[u8]| float_bytes(&PyBytes::new(text)).ok();
    assert_eq!(bytes(b"1.5"), Some(1.5));
    assert_eq!(bytes(b"\t1_0.5\n"), Some(10.5));
    assert_eq!(bytes("\u{661}".as_bytes()), None);
    assert_eq!(bytes(b"\x1c1"), None);
}
