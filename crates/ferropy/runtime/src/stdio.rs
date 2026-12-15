//! Text written to standard output and standard error.
//!
//! Python writes both streams in text mode, which turns every `"\n"` into
//! the platform's line separator: `"\r\n"` on Windows. Generated programs
//! print through [`println!`](crate::println) and
//! [`eprintln!`](crate::eprintln), which do the same and write unchanged
//! elsewhere.

#[cfg(any(windows, test))]
use std::borrow::Cow;
use std::{
    fmt,
    io::{self, ErrorKind, Write},
    process,
};

/// Print a line to standard output, translating line ends as Python does.
#[macro_export]
macro_rules! println {
    () => {
        $crate::stdio::print(::core::format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::stdio::print(::core::format_args!("{}\n", ::core::format_args!($($arg)*)))
    };
}

/// Print a line to standard error, translating line ends as Python does.
#[macro_export]
macro_rules! eprintln {
    () => {
        $crate::stdio::eprint(::core::format_args!("\n"))
    };
    ($($arg:tt)*) => {
        $crate::stdio::eprint(::core::format_args!("{}\n", ::core::format_args!($($arg)*)))
    };
}

/// Write `text` to standard output, translating line ends as Python does.
///
/// When standard output cannot be written, as when a reader closes the
/// pipe, the program reports the `OSError` and exits with status 1, as an
/// uncaught exception in Python does.
pub fn print(text: fmt::Arguments<'_>) {
    write(io::stdout().lock(), text, "stdout");
}

/// Write `text` to standard error, translating line ends as Python does.
///
/// When standard error cannot be written, the program exits with status 1.
pub fn eprint(text: fmt::Arguments<'_>) {
    write(io::stderr().lock(), text, "stderr");
}

fn write(mut stream: impl Write, text: fmt::Arguments<'_>, name: &str) {
    #[cfg(windows)]
    let result = stream.write_all(text_mode(&text.to_string()).as_bytes());
    #[cfg(not(windows))]
    let result = stream.write_fmt(text);
    if let Err(error) = result {
        // Reporting may fail too, as when standard error is the closed stream.
        let _ = writeln!(io::stderr(), "{}", os_error(&error, name));
        process::exit(1);
    }
}

// Describe a failed write as the last line of CPython's traceback does.
fn os_error(error: &io::Error, name: &str) -> String {
    let Some(code) = error.raw_os_error() else {
        let class = if error.kind() == ErrorKind::BrokenPipe {
            "BrokenPipeError"
        } else {
            "OSError"
        };
        return format!("{class}: cannot write to {name}: {error}");
    };
    #[cfg(windows)]
    let (errno, text) = {
        let (errno, text) = crt_errno(code);
        (errno, text.to_owned())
    };
    #[cfg(not(windows))]
    let (errno, text) = {
        let text = error.to_string();
        let text = text
            .strip_suffix(&format!(" (os error {code})"))
            .map_or_else(|| text.clone(), str::to_owned);
        (code, text)
    };
    // `EPIPE` is 32 on every supported platform.
    let class = if errno == 32 {
        "BrokenPipeError"
    } else {
        "OSError"
    };
    format!("{class}: [Errno {errno}] {text}")
}

// The errno that CPython reports for a Windows error from a write. Its
// writes go through the C runtime, which maps a broken pipe to `EPIPE` and
// the other codes a pipe or console write returns, such as a pipe being
// closed, to `EINVAL`.
#[cfg(any(windows, test))]
fn crt_errno(code: i32) -> (i32, &'static str) {
    const ERROR_BROKEN_PIPE: i32 = 109;
    if code == ERROR_BROKEN_PIPE {
        (32, "Broken pipe")
    } else {
        (22, "Invalid argument")
    }
}

// Translate line ends as a CPython text stream on Windows does: each `"\n"`
// becomes `"\r\n"`, even after a `"\r"`.
#[cfg(any(windows, test))]
fn text_mode(text: &str) -> Cow<'_, str> {
    if text.contains('\n') {
        Cow::Owned(text.replace('\n', "\r\n"))
    } else {
        Cow::Borrowed(text)
    }
}

#[cfg(test)]
mod tests {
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
}
