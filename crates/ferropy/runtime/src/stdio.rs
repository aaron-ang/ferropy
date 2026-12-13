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
    io::{self, Write},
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
/// # Panics
///
/// Panics if standard output cannot be written, as [`std::print!`] does.
pub fn print(text: fmt::Arguments<'_>) {
    write(io::stdout().lock(), text, "stdout");
}

/// Write `text` to standard error, translating line ends as Python does.
///
/// # Panics
///
/// Panics if standard error cannot be written, as [`std::eprint!`] does.
pub fn eprint(text: fmt::Arguments<'_>) {
    write(io::stderr().lock(), text, "stderr");
}

fn write(mut stream: impl Write, text: fmt::Arguments<'_>, name: &str) {
    #[cfg(windows)]
    let result = stream.write_all(text_mode(&text.to_string()).as_bytes());
    #[cfg(not(windows))]
    let result = stream.write_fmt(text);
    if let Err(error) = result {
        panic!("failed printing to {name}: {error}");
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
    use super::text_mode;

    #[test]
    fn text_mode_ends_every_line_with_crlf() {
        assert_eq!(text_mode("42"), "42");
        assert_eq!(text_mode("a\nb\n"), "a\r\nb\r\n");
        assert_eq!(text_mode("\n\n"), "\r\n\r\n");
        assert_eq!(text_mode("a\r\n"), "a\r\r\n");
    }
}
