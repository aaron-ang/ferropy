//! Text written to standard output and standard error.
//!
//! Python writes both streams in text mode, which turns every `"\n"` into
//! the platform's line separator: `"\r\n"` on Windows. Generated programs
//! print through [`print!`](crate::print), [`println!`](crate::println) and
//! [`eprintln!`](crate::eprintln), which do the same and write unchanged
//! elsewhere.

mod buffer;
mod input;
#[cfg(any(windows, test))]
mod text;

pub use self::input::input;

use std::{
    cell::RefCell,
    env,
    ffi::OsStr,
    fmt,
    fs::File,
    io::{self, ErrorKind, IsTerminal as _, Write},
    process::{self, ExitCode},
};

use self::buffer::Buffer;
use crate::{Exception, ExceptionKind, Python, Result, python};

struct Output {
    unbuffered: bool,
    buffered: Option<Buffer<File>>,
}

thread_local! {
    static OUTPUT: RefCell<Option<Output>> = const { RefCell::new(None) };
}

/// Run a standalone program and flush its standard output before reporting
/// an uncaught error and again at shutdown.
///
/// A failed finalization flush changes the exit status to 120. Libraries leave
/// stream ownership and process shutdown to their callers.
pub fn run(python: Python, program: impl FnOnce() -> Result<()>) -> ExitCode {
    python::set(python);
    let unbuffered = env::var_os("PYTHONUNBUFFERED").is_some_and(|value| unbuffered(&value));
    let buffered = if unbuffered || io::stdout().is_terminal() {
        Ok(None)
    } else {
        Buffer::stdout(python)
    };
    let buffered = match buffered {
        Ok(stream) => stream,
        Err(error) => {
            let _ = write(
                io::stderr().lock(),
                format_args!("{}\n", os_error(&error, "stdout")),
            );
            return ExitCode::FAILURE;
        }
    };
    OUTPUT.with_borrow_mut(|output| {
        *output = Some(Output {
            unbuffered,
            buffered,
        });
    });
    let status = finish(program().err().as_ref());
    // `ExitCode` holds fewer statuses than Windows and `SystemExit` allow.
    u8::try_from(status).map_or_else(|_| process::exit(status), ExitCode::from)
}

fn unbuffered(value: &OsStr) -> bool {
    !value.is_empty()
        && value.to_str().is_none_or(|value| {
            // CPython accepts a signed decimal integer with leading C whitespace;
            // negative, invalid and overflowing values enable the flag too.
            value
                .trim_start_matches(['\t', '\n', '\x0b', '\x0c', '\r', ' '])
                .parse::<i32>()
                != Ok(0)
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

fn finish(error: Option<&Exception>) -> i32 {
    // CPython tries this flush before the uncaught exception report,
    // and retries a failed flush during finalization. Successful scripts
    // also perform the first flush.
    let _ = flush_stdout();
    let (status, line) = error.map_or((0, None), Exception::ending);
    if let Some(line) = line {
        let _ = write(io::stderr().lock(), format_args!("{line}\n"));
    }
    let flushed = flush_stdout();
    let output = OUTPUT.with_borrow_mut(Option::take);
    if let Err(error) = flushed {
        let _ = write(
            io::stderr().lock(),
            format_args!(
                "Exception ignored while flushing sys.stdout:\n{}\n",
                os_error(&error, "stdout")
            ),
        );
        // BufWriter's destructor would retry the failed write.
        if let Some(stream) = output.and_then(|output| output.buffered) {
            stream.discard();
        }
        return 120;
    }
    status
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
        write(stream, text)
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
        text::write(&mut stream, text)
    }
    #[cfg(not(windows))]
    {
        stream.write_fmt(text)
    }
}

fn report(result: io::Result<()>, name: &str) {
    if let Err(error) = result {
        let error = os_error(&error, name);
        if OUTPUT.with_borrow(Option::is_some) {
            process::exit(finish(Some(&error)));
        }
        // Reporting may fail too, as when standard error is the closed stream.
        let _ = write(io::stderr().lock(), format_args!("{error}\n"));
        process::exit(1);
    }
}

fn os_error(error: &io::Error, name: &str) -> Exception {
    let Some(code) = error.raw_os_error() else {
        let kind = if error.kind() == ErrorKind::BrokenPipe {
            ExceptionKind::BrokenPipeError
        } else {
            ExceptionKind::OSError
        };
        return Exception::from_args(kind, format_args!("cannot use {name}: {error}"));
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
    let kind = if errno == 32 {
        ExceptionKind::BrokenPipeError
    } else {
        ExceptionKind::OSError
    };
    Exception::from_args(kind, format_args!("[Errno {errno}] {text}"))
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

#[cfg(test)]
mod tests;
