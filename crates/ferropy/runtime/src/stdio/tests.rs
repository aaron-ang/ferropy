use super::{crt_errno, text_mode};

#[cfg(unix)]
#[test]
fn closed_pipe_reports_broken_pipe_error() {
    use std::io;

    use super::os_error;

    let error = io::Error::from_raw_os_error(32);
    assert_eq!(
        os_error(&error, "stdout"),
        "BrokenPipeError: [Errno 32] Broken pipe"
    );
}

#[test]
fn windows_write_errors_map_as_the_c_runtime_does() {
    assert_eq!(crt_errno(109), (32, "Broken pipe"));
    // ERROR_NO_DATA: the pipe is being closed.
    assert_eq!(crt_errno(232), (22, "Invalid argument"));
}

#[test]
fn text_mode_ends_every_line_with_crlf() {
    assert_eq!(text_mode("42"), "42");
    assert_eq!(text_mode("a\nb\n"), "a\r\nb\r\n");
    assert_eq!(text_mode("\n\n"), "\r\n\r\n");
    assert_eq!(text_mode("a\r\n"), "a\r\r\n");
}

#[test]
fn unbuffered_environment_parses_cpython_flags() {
    use std::ffi::OsStr;

    for (value, expected) in [
        ("", false),
        ("0", false),
        ("1", true),
        ("00", false),
        ("+0", false),
        ("-0", false),
        (" \t0", false),
        ("0 ", true),
        ("-1", true),
        ("foo", true),
        ("0x0", true),
        ("2147483648", true),
    ] {
        assert_eq!(super::unbuffered(OsStr::new(value)), expected, "{value:?}");
    }
}
