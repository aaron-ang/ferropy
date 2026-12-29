use ferropy_runtime::{ExceptionKind, PyBytes, PyInt, Source, Value, strings};

#[test]
fn code_points_and_bounds() {
    let s = "aé🦀";
    assert_eq!(strings::length(s), 3.into());
    assert_eq!(strings::index(s, &(-3).into()).unwrap(), "a");
    for i in [3, -4, i64::MIN, i64::MAX] {
        assert!(strings::index(s, &i.into()).is_err());
    }
    assert!(strings::index(s, &(-PyInt::from(i64::MIN))).is_err());
}

#[test]
fn repr_matches_cpython() {
    let cases = [
        ("", "''"),
        ("a'b", r#""a'b""#),
        ("a\"b", r#"'a"b'"#),
        ("a'b\"c", r#"'a\'b"c'"#),
        ("tab\tnl\ncr\r\\", r"'tab\tnl\ncr\r\\'"),
        ("\x00\x1f\x7f", r"'\x00\x1f\x7f'"),
        ("é🦀", "'é🦀'"),
        (
            "\u{200b}\u{2028}\u{a0}\u{e0001}\u{e000}",
            r"'\u200b\u2028\xa0\U000e0001\ue000'",
        ),
        (" ", "' '"),
        ("\u{10ffff}", r"'\U0010ffff'"),
    ];
    for (value, expected) in cases {
        assert_eq!(strings::repr(value), expected, "{value:?}");
    }
}

#[test]
fn split_matches_cpython() {
    let words = |list: ferropy_runtime::PyList| list.to_str().unwrap();
    assert_eq!(
        words(strings::split("\x1c a\x1fb\u{85}c", None, &(-1).into()).unwrap()),
        "['a', 'b', 'c']"
    );
    assert_eq!(
        words(strings::split("a,,b", Some(","), &(-1).into()).unwrap()),
        "['a', '', 'b']"
    );
    assert_eq!(words(strings::split("", None, &(-1).into()).unwrap()), "[]");
    assert_eq!(
        words(strings::split("", Some(","), &(-1).into()).unwrap()),
        "['']"
    );
    let error = strings::split("a", Some(""), &(-1).into()).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::ValueError);
}

#[test]
fn ascii_escapes_code_points_outside_ascii() {
    assert_eq!(strings::ascii("'abc'"), "'abc'");
    assert_eq!(strings::ascii("'é\u{2028}🦀'"), r"'\xe9\u2028\U0001f980'");
}

#[test]
fn join_reads_every_item_before_it_checks_one() {
    let source = || {
        let late = strings::partition("", "").unwrap_err();
        Source::fallible([Ok(Value::Int(1.into())), Err(late)])
    };
    let error = strings::join(",", source()).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::ValueError);
    let error = PyBytes::default().join(source()).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::ValueError);
    let error = strings::join(",", Source::values([Value::Int(1.into())])).unwrap_err();
    assert_eq!(error.kind(), ExceptionKind::TypeError);
}
