use super::{Encoding, Errors, PyBytes};
use crate::{ExceptionKind, PyInt, Slice, Value};

fn bytes(contents: &[u8]) -> PyBytes {
    PyBytes::new(contents)
}

fn within(lower: Option<i64>, upper: Option<i64>) -> Slice {
    Slice::new(lower.map(PyInt::from), upper.map(PyInt::from), None).expect("a slice")
}

#[test]
fn windows_past_the_end_match_nothing() {
    let data = bytes(b"abc");
    let empty = Value::Bytes(bytes(b""));
    let find = |lower, upper| {
        data.find(&empty, within(lower, upper))
            .expect("a position")
            .small()
    };
    assert_eq!(find(Some(3), None), Some(3));
    assert_eq!(find(Some(4), None), Some(-1));
    assert_eq!(find(Some(2), Some(1)), Some(-1));
    assert_eq!(find(Some(-9), Some(-1)), Some(0));
}

#[test]
fn sizes_that_do_not_fit_raise() {
    let huge = PyInt::from(i64::MAX);
    let kind = |result: crate::Result<PyBytes>| result.expect_err("no memory").kind();
    assert_eq!(kind(PyBytes::zeros(&huge)), ExceptionKind::MemoryError);
    assert_eq!(
        kind(bytes(b"a").center(&huge, &bytes(b" "))),
        ExceptionKind::MemoryError
    );
}

#[test]
fn decode_errors_name_the_reason() {
    let message = |contents: &[u8]| {
        bytes(contents)
            .decode(Encoding::Utf8, Errors::Strict)
            .expect_err("not UTF-8")
            .to_string()
    };
    assert!(message(b"a\xff").ends_with("byte 0xff in position 1: invalid start byte"));
    assert!(message(b"\xe2\x82").ends_with("bytes in position 0-1: unexpected end of data"));
    assert!(message(b"\xe2\x82a").ends_with("bytes in position 0-1: invalid continuation byte"));
    assert!(message(b"\xc3(").ends_with("byte 0xc3 in position 0: invalid continuation byte"));
}

#[test]
fn encode_errors_cover_a_run_of_characters() {
    let error = PyBytes::encode("aéßb", Encoding::Ascii, Errors::Strict).expect_err("not ASCII");
    assert_eq!(error.kind(), ExceptionKind::UnicodeEncodeError);
    assert!(error.to_string().contains("characters in position 1-2"));
}
