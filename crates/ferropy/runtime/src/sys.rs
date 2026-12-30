//! The values and functions of Python's `sys` module that programs use.

use std::{cell::OnceCell, env, ffi::OsString};

use crate::{Exception, ExceptionKind, PyList, Result, Value, raise};

/// `sys.maxsize`: the largest value of a `Py_ssize_t`.
pub const MAXSIZE: i64 = isize::MAX as i64;

thread_local! {
    static ARGV: OnceCell<PyList> = const { OnceCell::new() };
}

/// `sys.argv`: the program's path and arguments.
///
/// The list is created on first use and shared, so changes made through one
/// reference are seen through every other.
///
/// # Errors
/// Raises `ValueError` when an argument is not valid Unicode.
pub fn argv() -> Result<PyList> {
    ARGV.with(|argv| {
        if let Some(list) = argv.get() {
            return Ok(list.clone());
        }
        let list = decode(env::args_os())?;
        Ok(argv.get_or_init(|| list).clone())
    })
}

fn decode(arguments: impl Iterator<Item = OsString>) -> Result<PyList> {
    let values = arguments
        .map(|argument| {
            argument
                .into_string()
                .map(Value::Str)
                .map_err(|_| raise!(ValueError, "command line argument is not valid Unicode"))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(PyList::new(values))
}

/// `sys.exit(status)`: raise `SystemExit` with the status as its argument.
///
/// No status, or `None`, raises `SystemExit` without arguments, a tuple holds
/// all of its arguments, and a `SystemExit` is raised itself.
///
/// # Errors
/// Always returns the `SystemExit` that ends the program or is caught.
pub fn exit(status: Option<Value>) -> Result<()> {
    if let Some(status @ Value::Object(_)) = &status
        && let Ok(exception) = Exception::try_from(status.clone())
        && exception.is(ExceptionKind::SystemExit)
    {
        return Err(exception);
    }
    let arguments = match status {
        None | Some(Value::None) => Vec::new(),
        Some(Value::Tuple(arguments)) => arguments.into_iter().collect(),
        Some(status) => vec![status],
    };
    Err(Exception::raised(ExceptionKind::SystemExit, arguments))
}

#[cfg(test)]
mod tests;
