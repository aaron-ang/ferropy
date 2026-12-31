//! Import native module top levels using `PathFinder`'s specs, preserving file,
//! package, and cached paths. Restore the source loader in `__loader__` and
//! `__spec__.loader` for inspection and resources. Importlib retains control
//! of locks, `sys.modules`, circular imports, and failed-module cleanup.

use std::ffi::CStr;

use pyo3::{
    Bound, PyResult, Python,
    types::{PyAnyMethods as _, PyCFunction, PyDict, PyDictMethods as _, PyModule, PyTuple},
};

use crate::guard;

/// A module whose top level runs natively.
pub struct Module {
    /// The module's dotted name.
    pub name: &'static str,
    /// Run the module's top level in the module that `importlib` created.
    pub exec: for<'py> fn(&Bound<'py, PyModule>) -> PyResult<()>,
}

// A small finder in Python reuses `PathFinder` and `importlib` and needs no
// classes defined in Rust.
const FINDER: &CStr =
    match CStr::from_bytes_with_nul(concat!(include_str!("finder.py"), "\0").as_bytes()) {
        Ok(script) => script,
        Err(_) => panic!("finder.py holds a NUL byte"),
    };

/// Import each of `modules` by running its native top level, from now on.
///
/// # Errors
///
/// Returns the error that installing the finder raises.
pub fn install(py: Python<'_>, modules: &'static [Module]) -> PyResult<()> {
    let table = PyDict::new(py);
    for module in modules {
        let exec = module.exec;
        let run = PyCFunction::new_closure(
            py,
            None,
            None,
            move |args: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| {
                guard(|| {
                    let source = args.get_item(0)?;
                    let module = args.get_item(1)?.cast_into::<PyModule>()?;
                    module.setattr("__loader__", &source)?;
                    module.getattr("__spec__")?.setattr("loader", &source)?;
                    exec(&module)
                })
            },
        )?;
        table.set_item(module.name, run)?;
    }
    let globals = PyDict::new(py);
    globals.set_item("__name__", "ferropy")?;
    globals.set_item("modules", table)?;
    py.run(FINDER, Some(&globals), None)
}
