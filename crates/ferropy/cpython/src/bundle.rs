//! Serve the first-party modules that a native extension bundles under their
//! own names. Importlib keeps the locks, `sys.modules` and failed-module
//! cleanup. The specs point beside the extension, so `__file__`,
//! `__package__`, `__path__` and `__spec__` match the source the extension
//! was built from.

use std::{
    ffi::{CStr, c_void},
    ptr,
    sync::Once,
};

use pyo3::{
    Bound, Py, PyAny, PyResult, Python,
    exceptions::PyImportError,
    ffi, intern,
    types::{
        PyAnyMethods as _, PyCFunction, PyDict, PyDictMethods as _, PyList, PyListMethods as _,
        PyModule, PyModuleMethods as _, PyString, PyStringMethods as _, PyTuple,
    },
};

use crate::guard;

/// Run a bundled module's top level in the module that `importlib` created.
pub type Exec = for<'py> fn(&Bound<'py, PyModule>) -> PyResult<()>;

/// What a bundled module is.
pub enum Kind {
    /// A module, which runs its top level.
    Module(Exec),
    /// A package, whose submodules lie in the directory beside its
    /// `__init__.py`, and which runs its top level.
    Package(Exec),
    /// A directory without `__init__.py` that holds bundled modules.
    Namespace,
}

/// A first-party module that an extension bundles.
pub struct Module {
    /// The module's dotted name in the program, from the package's name when
    /// the entry is a package.
    pub name: &'static str,
    /// The file the module would have beside the extension, relative to its
    /// directory.
    pub path: &'static str,
    /// What the module is.
    pub kind: Kind,
    /// The module's source, which `inspect` and `linecache` read once the
    /// file is gone.
    pub source: &'static str,
}

// A small finder in Python reuses `PathFinder` for the sources beside the
// extension that come earlier on `sys.path`. Everything else comes from the
// table, and importlib runs the modules through their loaders.
const BUNDLE: &CStr =
    match CStr::from_bytes_with_nul(concat!(include_str!("bundle.py"), "\0").as_bytes()) {
        Ok(script) => script,
        Err(_) => panic!("bundle.py holds a NUL byte"),
    };

/// Install a finder for `modules`, which the entry module `entry` bundles.
/// `private` is the namespace that the entry's functions read while it
/// initializes, and `package` is the entry's name when it is a package.
///
/// # Errors
///
/// Returns the error that installing the finder raises.
pub fn install<'py>(
    entry: &Bound<'py, PyModule>,
    private: &Bound<'py, PyModule>,
    package: Option<&str>,
    modules: &[Module],
) -> PyResult<Bound<'py, PyAny>> {
    let py = entry.py();
    let table = PyList::empty(py);
    for module in modules {
        let (kind, run) = match module.kind {
            Kind::Module(exec) => ("module", Some(runner(py, exec, entry, private)?)),
            Kind::Package(exec) => ("package", Some(runner(py, exec, entry, private)?)),
            Kind::Namespace => ("namespace", None),
        };
        table.append((
            PyString::new(py, module.name),
            PyString::new(py, module.path),
            kind,
            run,
            PyString::new(py, module.source),
        ))?;
    }
    let namespace = PyDict::new(py);
    namespace.set_item("__name__", "ferropy")?;
    py.run(BUNDLE, Some(&namespace), None)?;
    let install = namespace
        .get_item("install")?
        .ok_or_else(|| PyImportError::new_err("the bundle finder has no install function"))?;
    install.call1((entry, private, package, table))
}

/// Bind the direct submodules of the entry on the public module. Call this
/// after the entry's top level has run and before its exports are added.
///
/// # Errors
///
/// Returns the error that the finder's `publish` raises.
pub fn publish(finder: &Bound<'_, PyAny>) -> PyResult<()> {
    finder
        .call_method0(intern!(finder.py(), "publish"))
        .map(drop)
}

/// The private namespace and the finder of an entry that [`early_bundle!`]
/// started.
///
/// # Errors
///
/// Returns `ImportError` if the finder is no longer on `sys.meta_path`.
///
/// [`early_bundle!`]: crate::early_bundle
pub fn started<'py>(
    entry: &Bound<'py, PyModule>,
) -> PyResult<(Bound<'py, PyModule>, Bound<'py, PyAny>)> {
    let py = entry.py();
    let finders = py
        .import(intern!(py, "sys"))?
        .getattr(intern!(py, "meta_path"))?;
    for finder in finders.try_iter()? {
        let finder = finder?;
        if finder
            .getattr_opt(intern!(py, "entry"))?
            .is_some_and(|started| started.is(entry))
        {
            let private = finder.getattr(intern!(py, "private"))?.cast_into()?;
            return Ok((private, finder));
        }
    }
    Err(PyImportError::new_err(
        "the bundle finder is no longer on sys.meta_path",
    ))
}

/// Export `$symbol` as the initialization function of the `#[pymodule]`
/// function `$module`, and run `$start` when `CPython` creates the module.
///
/// Before 3.13, an import of a submodule does not wait for a parent that
/// another thread is initializing. The finder must therefore be installed
/// before the entry is in `sys.modules`, or that import reads the disk.
#[macro_export]
macro_rules! early_bundle {
    ($symbol:literal, $module:ident, $start:ident) => {
        unsafe extern "C" fn create(
            spec: *mut ::pyo3::ffi::PyObject,
            _: *mut ::pyo3::ffi::PyModuleDef,
        ) -> *mut ::pyo3::ffi::PyObject {
            // SAFETY: CPython calls the slot attached, with the module's spec.
            unsafe { $crate::bundle::create(spec, $start) }
        }

        #[unsafe(export_name = $symbol)]
        unsafe extern "C" fn initialize() -> *mut ::pyo3::ffi::PyObject {
            // SAFETY: CPython calls this attached, and pyo3's function returns
            // its static definition.
            unsafe { $crate::bundle::with_create($module::__pyo3_init(), create) }
        }
    };
}

#[doc(hidden)]
pub type Create =
    unsafe extern "C" fn(*mut ffi::PyObject, *mut ffi::PyModuleDef) -> *mut ffi::PyObject;

/// Create the module that `spec` describes and run `start` on it.
///
/// # Safety
///
/// The caller is attached to the interpreter, and `spec` is a valid object.
#[doc(hidden)]
pub unsafe fn create(
    spec: *mut ffi::PyObject,
    start: for<'py> fn(&Bound<'py, PyModule>) -> PyResult<()>,
) -> *mut ffi::PyObject {
    guard(|| {
        // SAFETY: the caller is attached and passes a valid object.
        let (py, spec) = unsafe {
            let py = Python::assume_attached();
            (py, Bound::from_borrowed_ptr(py, spec))
        };
        let created = || -> PyResult<Bound<'_, PyModule>> {
            let name = spec.getattr(intern!(py, "name"))?.cast_into::<PyString>()?;
            let module = PyModule::new(py, name.to_str()?)?;
            module.setattr(intern!(py, "__spec__"), &spec)?;
            start(&module)?;
            Ok(module)
        };
        match created() {
            Ok(module) => module.into_ptr(),
            Err(error) => {
                error.restore(py);
                ptr::null_mut()
            }
        }
    })
}

/// Add a create slot to the definition that pyo3 returned.
///
/// # Safety
///
/// The caller is attached to the interpreter, and `definition` is null or a
/// static `PyModuleDef` whose slots end with a zeroed one.
#[doc(hidden)]
pub unsafe fn with_create(definition: *mut ffi::PyObject, create: Create) -> *mut ffi::PyObject {
    // An extension links its own copy of this crate and has one definition.
    static ADDED: Once = Once::new();
    if definition.is_null() {
        return definition;
    }
    ADDED.call_once(|| {
        let module = definition.cast::<ffi::PyModuleDef>();
        // SAFETY: the caller guarantees a valid definition, which only this
        // closure changes, before CPython first reads it. CPython keeps the
        // definition for the life of the process, as the leaked slots do.
        unsafe {
            let mut slot = (*module).m_slots;
            let mut slots = vec![ffi::PyModuleDef_Slot {
                slot: ffi::Py_mod_create,
                value: create as *mut c_void,
            }];
            loop {
                slots.push(ptr::read(slot));
                if (*slot).slot == 0 {
                    break;
                }
                slot = slot.add(1);
            }
            (*module).m_slots = slots.leak().as_mut_ptr();
        }
    });
    definition
}

// Runs a bundled module's top level, then binds a direct submodule of the
// entry on the private namespace, where the entry's functions read it. Like
// importlib, it binds on an import but not on a reload.
fn runner<'py>(
    py: Python<'py>,
    exec: Exec,
    entry: &Bound<'py, PyModule>,
    private: &Bound<'py, PyModule>,
) -> PyResult<Bound<'py, PyAny>> {
    let entry: Py<PyModule> = entry.clone().unbind();
    let private: Py<PyModule> = private.clone().unbind();
    let run = PyCFunction::new_closure(
        py,
        None,
        None,
        move |args: &Bound<'_, PyTuple>, _: Option<&Bound<'_, PyDict>>| {
            guard(|| -> PyResult<()> {
                let module = args.get_item(0)?.cast_into::<PyModule>()?;
                let py = module.py();
                // The module's own code can replace its name and its spec.
                let name = module.name()?;
                let importing = module
                    .getattr(intern!(py, "__spec__"))?
                    .getattr_opt(intern!(py, "_initializing"))?;
                exec(&module)?;
                if !importing.is_some_and(|value| value.is_truthy().unwrap_or(false)) {
                    return Ok(());
                }
                let Some((parent, last)) = name.to_str()?.rsplit_once('.') else {
                    return Ok(());
                };
                if parent != entry.bind(py).name()?.to_str()? {
                    return Ok(());
                }
                let modules = py
                    .import(intern!(py, "sys"))?
                    .getattr(intern!(py, "modules"))?
                    .cast_into::<PyDict>()?;
                if let Some(submodule) = modules.get_item(&name)? {
                    private.bind(py).setattr(last, submodule)?;
                }
                Ok(())
            })
        },
    )?;
    Ok(run.into_any())
}
