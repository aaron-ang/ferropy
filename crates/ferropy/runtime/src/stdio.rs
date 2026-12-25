//! Text written to standard output and standard error.
//!
//! Python writes both streams in text mode, which turns every `"\n"` into
//! the platform's line separator: `"\r\n"` on Windows. Generated programs
//! print through [`print!`](crate::print), [`println!`](crate::println) and
//! [`eprintln!`](crate::eprintln), which do the same and write unchanged
//! elsewhere.

#[cfg(any(windows, test))]
use std::borrow::Cow;
use std::{
    cell::RefCell,
    env,
    ffi::OsStr,
    fmt,
    io::{self, BufWriter, ErrorKind, IsTerminal as _, Stdout, Write},
    process::{self, ExitCode},
};

use crate::{Python, Result};

// BufWriter bypasses its buffer for large writes. Python 3.14+ retains
// their unwritten bytes too, so only a failed direct write needs a new buffer.
struct Retained<'a>(&'a mut BufWriter<Stdout>);

impl Write for Retained<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        let result = self.0.write(bytes);
        if result.is_err() && self.0.buffer().is_empty() {
            let mut pending = BufWriter::with_capacity(bytes.len().saturating_add(1), io::stdout());
            pending.write_all(bytes)?;
            *self.0 = pending;
        }
        result
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

struct Output {
    python: Python,
    unbuffered: bool,
    buffered: Option<BufWriter<Stdout>>,
}

thread_local! {
    static OUTPUT: RefCell<Option<Output>> = const { RefCell::new(None) };
}

/// Run a standalone program and flush its standard output before reporting
/// an uncaught error and again at shutdown.
///
/// A failed shutdown flush changes the exit status to 120. Libraries leave
/// stream ownership and process shutdown to their callers.
pub fn run(python: Python, program: impl FnOnce() -> Result<()>) -> ExitCode {
    let unbuffered = env::var_os("PYTHONUNBUFFERED").is_some_and(|value| unbuffered(&value));
    OUTPUT.with_borrow_mut(|output| {
        *output = Some(Output {
            python,
            unbuffered,
            buffered: (!unbuffered && !io::stdout().is_terminal())
                .then(|| BufWriter::new(io::stdout())),
        });
    });
    let result = program();
    ExitCode::from(finish(
        python,
        result
            .as_ref()
            .err()
            .map(|error| error as &dyn fmt::Display),
    ))
}

fn unbuffered(value: &OsStr) -> bool {
    !value.is_empty()
        && value.to_str().is_none_or(|value| {
            // CPython accepts a signed decimal integer with leading C whitespace;
            // negative, invalid and overflowing values enable the flag too.
            value.trim_ascii_start().parse::<i32>() != Ok(0)
        })
}

fn flush_stdout() -> io::Result<()> {
    OUTPUT.with_borrow_mut(|output| match output {
        // CPython's unbuffered FileIO.flush() has no pending bytes to write.
        Some(output) if output.unbuffered => Ok(()),
        Some(Output {
            buffered: Some(stream),
            ..
        }) => stream.flush(),
        _ => io::stdout().lock().flush(),
    })
}

fn finish(python: Python, error: Option<&dyn fmt::Display>) -> u8 {
    if let Some(error) = error {
        // CPython tries this flush before the uncaught exception report,
        // and retries a failed flush during finalization.
        let _ = flush_stdout();
        let _ = write(io::stderr().lock(), format_args!("{error}\n"));
    }
    let flushed = flush_stdout();
    let output = OUTPUT.with_borrow_mut(Option::take);
    if let Err(error) = flushed {
        let message = match python {
            Python::V3_11 | Python::V3_12 => {
                "Exception ignored in: <_io.TextIOWrapper name='<stdout>' mode='w' encoding='utf-8'>"
            }
            Python::V3_13 => "Exception ignored on flushing sys.stdout:",
            Python::V3_14 | Python::V3_15 => "Exception ignored while flushing sys.stdout:",
        };
        let _ = write(
            io::stderr().lock(),
            format_args!("{message}\n{}\n", os_error(&error, "stdout")),
        );
        // BufWriter's destructor would retry the failed write.
        if let Some(stream) = output.and_then(|output| output.buffered) {
            let _ = stream.into_parts();
        }
        return 120;
    }
    u8::from(error.is_some())
}

/// Print to standard output, translating line ends as Python does.
#[macro_export]
macro_rules! print {
    ($($arg:tt)*) => {
        $crate::stdio::print(::core::format_args!($($arg)*))
    };
}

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
/// pipe, the program reports the `OSError` and exits. Standalone programs
/// also finalize their streams, which can change status 1 to 120.
pub fn print(text: fmt::Arguments<'_>) {
    let result = OUTPUT.with_borrow_mut(|output| {
        let Some(output) = output else {
            return write(io::stdout().lock(), text);
        };
        let Some(stream) = output.buffered.as_mut() else {
            let mut stream = io::stdout().lock();
            let result = write(&mut stream, text);
            return if output.unbuffered {
                result.and_then(|()| stream.flush())
            } else {
                result
            };
        };
        let result = if output.python >= Python::V3_14 {
            write(Retained(stream), text)
        } else {
            write(stream, text)
        };
        if result.is_err()
            && output.python < Python::V3_14
            && let Some(stream) = output.buffered.take()
        {
            // Earlier TextIOWrapper releases consume pending text when
            // an implicit write fails, unlike explicit flush.
            let _ = stream.into_parts();
        }
        result
    });
    report(result, "stdout");
}

/// Write `text` to standard error, translating line ends as Python does.
///
/// When standard error cannot be written, the program exits.
pub fn eprint(text: fmt::Arguments<'_>) {
    report(write(io::stderr().lock(), text), "stderr");
}

/// Flush standard output, as `print(..., flush=True)` does.
///
/// When standard output cannot be written, the program reports the
/// `OSError` and exits. A failed finalization flush changes status 1 to 120
/// in standalone programs.
pub fn flush() {
    report(flush_stdout(), "stdout");
}

fn write(mut stream: impl Write, text: fmt::Arguments<'_>) -> io::Result<()> {
    #[cfg(windows)]
    {
        stream.write_all(text_mode(&text.to_string()).as_bytes())
    }
    #[cfg(not(windows))]
    {
        stream.write_fmt(text)
    }
}

fn report(result: io::Result<()>, name: &str) {
    if let Err(error) = result {
        let error = os_error(&error, name);
        if let Some(python) =
            OUTPUT.with_borrow(|output| output.as_ref().map(|output| output.python))
        {
            process::exit(i32::from(finish(python, Some(&error))));
        }
        // Reporting may fail too, as when standard error is the closed stream.
        let _ = write(io::stderr().lock(), format_args!("{error}\n"));
        process::exit(1);
    }
}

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
mod tests;
