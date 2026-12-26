use super::*;

#[test]
fn requires_interpreter_validation_for_non_utf8_source() {
    let declared = |code: &[u8]| parse(code).err();
    let latin = Some("latin-1".to_owned());
    assert_eq!(declared("# coding: latin-1\nx = 'é'\n".as_bytes()), latin);
    assert_eq!(declared(b"# coding: latin-1\nx = '\xe9'\n"), latin);
    assert_eq!(declared("\n# coding: latin-1\nx = 'é'\n".as_bytes()), latin);
    // A byte order mark counts as non-ASCII.
    assert_eq!(declared("\u{feff}# coding: latin-1\n".as_bytes()), latin);
    assert_eq!(
        declared("x = 1\n# coding: latin-1\ny = 'é'\n".as_bytes()),
        None
    );
    assert_eq!(declared(b"# coding: latin-1\nx = 1\n"), latin);
    assert_eq!(declared("# coding=UTF_8\nx = 'é'\n".as_bytes()), None);
    // CPython fails to import these too, with the same error.
    assert!(parse(b"x = '\xe9'\n").unwrap().is_none());
    assert!(parse(b"print 'x'\n").unwrap().is_none());
}

#[test]
fn unknown_ascii_cookie_is_not_parsed_without_interpreter_validation() {
    let source = b"# coding: ferropy-unknown-encoding\nimport tkinter\n";
    assert!(source.is_ascii());
    assert_eq!(parse(source).unwrap_err(), "ferropy-unknown-encoding");
}
