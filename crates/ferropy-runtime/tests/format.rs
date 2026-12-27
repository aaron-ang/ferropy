use ferropy_runtime::{ExceptionKind, PyInt, Python, format};

#[test]
fn widths_and_precisions_take_any_decimal_digits() {
    let python = Python::V3_12;
    assert_eq!(
        format::int(&PyInt::from(42), "\u{663}\u{660}", python).unwrap(),
        format!("{:>30}", 42)
    );
    assert_eq!(format::float(2.5, ".\u{662}f", python).unwrap(), "2.50");
    assert_eq!(
        format::int(&PyInt::from(5), "\u{e51}\u{e50}d", python).unwrap(),
        format!("{:>10}", 5)
    );
    let error = format::int(&PyInt::from(1), &"9".repeat(20), python).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::ValueError,
            "Too many decimal digits in format string"
        )
    );
}

#[test]
fn python_3_14_groups_fraction_digits() {
    let cases = [
        (
            ",.2_f",
            "Invalid format specifier ',.2_f' for object of type 'float'",
            "1,234.50",
        ),
        (".,f", "Format specifier missing precision", "1234.500,000"),
    ];
    for (spec, before, after) in cases {
        let error = format::float(1234.5, spec, Python::V3_13).unwrap_err();
        assert_eq!(
            (error.kind(), error.message().as_str()),
            (ExceptionKind::ValueError, before),
            "{spec}"
        );
        assert_eq!(format::float(1234.5, spec, Python::V3_14).unwrap(), after);
    }
}

// Python returns a lone surrogate, which a Rust string cannot hold.
#[test]
fn surrogate_characters_raise() {
    let error = format::int(&PyInt::from(0xD800), "c", Python::V3_12).unwrap_err();
    assert_eq!(
        (error.kind(), error.message().as_str()),
        (
            ExceptionKind::ValueError,
            "lone surrogate code points are not supported"
        )
    );
}
