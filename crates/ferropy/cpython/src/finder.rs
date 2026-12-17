//! Import the modules whose top level runs natively.
//!
//! A finder ahead of `PathFinder` takes the spec that `PathFinder` finds for
//! each such module, so the module's file, package path and cached path are
//! the ones its source would have. `importlib` creates the module as for
//! source, and the loader runs the native top level in place of the source.
//! The source's own loader then becomes `__loader__` and `__spec__.loader`,
//! so `linecache`, `inspect` and resource readers find the source. Imports
//! stay `importlib`'s, so locking, `sys.modules`, circular imports and the
//! removal of a module that raised behave as in `CPython`.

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
const FINDER: &CStr = c"
import sys
from functools import partial
from importlib import _bootstrap
from importlib.machinery import PathFinder


class Loader:
    def __init__(self, source, run):
        self.source = source
        # A builtin adds no frame, so importlib removes its own frames from
        # the traceback of a top level that raised, as it does for source.
        self.exec_module = partial(_bootstrap._call_with_frames_removed, run, source)

    # The source's loader answers everything else, such as get_source. Legacy
    # callers of load_module or get_code, such as runpy, run the source.
    def __getattr__(self, name):
        if name == 'source':
            raise AttributeError(name)
        return getattr(self.source, name)


class Finder:
    def __init__(self, modules):
        self.modules = modules

    def find_spec(self, name, path=None, target=None):
        run = self.modules.get(name)
        if run is None:
            return None
        spec = PathFinder.find_spec(name, path, target)
        if spec is not None and spec.loader is not None:
            spec.loader = Loader(spec.loader, run)
        return spec


sys.meta_path.insert(sys.meta_path.index(PathFinder), Finder(modules))
";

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
