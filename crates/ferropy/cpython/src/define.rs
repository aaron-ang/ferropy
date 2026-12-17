//! Run a definition from a module's source, as the module's own code runs it.

use std::ffi::c_int;

use pyo3::{
    Bound, PyResult,
    types::{PyAnyMethods as _, PyDict},
};

/// Run `source`, a top-level statement such as a `def` that starts on line
/// `line` of the file `filename`, in the module namespace `globals`.
///
/// The statement compiles with the future `flags` of its module and nothing
/// inherited from the caller. Its code objects carry `filename` and the
/// statement's own line numbers, so tracebacks, `inspect` and function
/// watchers see what they would if the module ran from source. `compile`
/// and `exec` come from `builtins`, where `importlib` finds them too.
///
/// # Errors
///
/// Returns the error that compiling or running the statement raises.
pub fn define(
    globals: &Bound<'_, PyDict>,
    filename: &str,
    line: usize,
    source: &str,
    flags: c_int,
) -> PyResult<()> {
    let builtins = globals.py().import("builtins")?;
    // Blank lines put the statement on its own line.
    let text = "\n".repeat(line.saturating_sub(1)) + source;
    let code = builtins
        .getattr("compile")?
        .call1((text, filename, "exec", flags, true))?;
    builtins.getattr("exec")?.call1((code, globals))?;
    Ok(())
}
