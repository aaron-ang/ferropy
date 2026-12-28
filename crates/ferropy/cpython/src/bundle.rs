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
const BUNDLE: &CStr = c"
import os
import sys
from functools import partial
from importlib import _bootstrap, _bootstrap_external
from importlib.machinery import ExtensionFileLoader, ModuleSpec, PathFinder, SourceFileLoader
from importlib.util import spec_from_file_location

# Marks the spec of each module that a finder returns, so that every extension
# recognizes a package that another serves.
MARK = 'ferropy bundle'


# A spelling that all paths of one directory share.
def key(path):
    return os.path.normcase(os.path.realpath(path))


class Loader(SourceFileLoader):
    def __init__(self, name, path, source, run):
        super().__init__(name, path)
        self.source = source
        self.exec_module = partial(_bootstrap._call_with_frames_removed, run)

    def get_source(self, name):
        return self.source

    def get_code(self, name):
        return self.source_to_code(self.source, self.path)


class Finder:
    def __init__(self, entry, private, file, directory, modules):
        self.entry = entry
        self.private = private
        self.file = file
        self.directory = directory
        self.modules = modules

    def find_spec(self, name, path=None, target=None):
        found = self.modules.get(name)
        if found is None:
            return None
        # A reload of an extension that another one also bundles stays with it.
        if target is not None and isinstance(getattr(target, '__loader__', None), ExtensionFileLoader):
            return None
        location, kind, run, source = found
        parent = name.rpartition('.')[0]
        # A submodule comes only from its package, which the entry or a bundle
        # started. Otherwise the package's own path decides.
        if parent and not self.owns(parent, path, location, kind):
            return None
        if kind == 'namespace':
            return self.namespace(name, path, location)
        if not parent:
            spec = self.earlier(name)
            if spec is not None:
                return spec
        if kind == 'package':
            spec = spec_from_file_location(
                name, location, loader=Loader(name, location, source, run),
                submodule_search_locations=[os.path.dirname(location)])
        else:
            spec = spec_from_file_location(name, location, loader=Loader(name, location, source, run))
        spec.loader_state = MARK
        return spec

    # The entry and its private namespace stand for the package while the
    # entry initializes, as long as its path holds the submodule. A bundled
    # namespace may already hold portions from elsewhere. A package belongs to a
    # bundle when a bundle serves it, or it is an extension itself, and its
    # directory holds the submodule.
    def owns(self, parent, path, location, kind):
        module = sys.modules.get(parent)
        holder = os.path.dirname(location)
        if kind == 'package':
            holder = os.path.dirname(holder)
        held = path is not None and key(holder) in map(key, path)
        if module is self.entry or module is self.private:
            return held
        spec = getattr(module, '__spec__', None)
        if spec is None:
            return False
        if spec.origin is None:
            namespace = parent in self.modules and self.modules[parent][1] == 'namespace'
            return namespace and (held or not self.abandoned())
        if spec.loader_state != MARK and not isinstance(spec.loader, ExtensionFileLoader):
            return False
        return held

    # Whether the entry failed and its directory is no longer on `sys.path`.
    # Sources elsewhere then win, as they would if the extension were not there.
    def abandoned(self):
        if sys.modules.get(self.entry.__name__) in (self.entry, self.private):
            return False
        return self.position() is None

    def position(self):
        for position, entry in enumerate(sys.path):
            if isinstance(entry, str) and key(entry or os.curdir) == key(self.directory):
                return position
        return None

    # A module beside the extension is shadowed by a source earlier on
    # `sys.path`, as it would be if the extension were not there.
    def earlier(self, name):
        if self.abandoned():
            return PathFinder.find_spec(name)
        position = self.position()
        if position is None:
            return None
        spec = PathFinder.find_spec(name, sys.path[:position])
        return spec if spec is not None and spec.loader is not None else None

    # A regular package anywhere on the search path wins over a namespace,
    # and namespace portions merge as they do for source.
    def namespace(self, name, path, location):
        spec = PathFinder.find_spec(name, path)
        if spec is not None and spec.loader is not None:
            return spec
        locations = list(spec.submodule_search_locations) if spec is not None else []
        if key(location) not in map(key, locations) and not (locations and self.abandoned()):
            locations.append(location)
        # The path follows later changes of its parent's path, as it does for
        # source.
        def find(name, path):
            return self.namespace(name, path, location)

        namespace = ModuleSpec(name, None, is_package=True)
        namespace.submodule_search_locations = _bootstrap_external._NamespacePath(name, locations, find)
        return namespace

    # Binds on the public module each direct submodule that the private
    # namespace still holds under its name.
    def publish(self):
        for name, value in list(vars(self.private).items()):
            if value is not None and sys.modules.get(f'{self.entry.__name__}.{name}') is value:
                setattr(self.entry, name, value)


def install(entry, private, package, modules):
    file = entry.__spec__.origin
    # The paths in the table start at the directory that holds the package. Its
    # own modules lie beside the extension, whatever that directory is called.
    location = os.path.abspath(file)
    # `..` after a symbolic link must stay, because it leaves the link's target.
    if key(location) != key(file):
        location = os.path.join(os.getcwd(), file)
    home = directory = os.path.dirname(location)
    if package is not None:
        directory = os.path.dirname(home)
    table = {}
    for name, rel, kind, run, source in modules:
        base = directory
        if package is not None and name.startswith(package + '.'):
            name = entry.__name__ + name[len(package):]
            base = home
            rel = rel.partition('/')[2]
        # The table separates directories with `/` on every platform.
        table[name] = (os.path.join(base, *rel.split('/')), kind, run, source)
    finder = Finder(entry, private, file, directory, table)
    # A new initialization of the entry replaces the finder of the last one.
    sys.meta_path[:] = [f for f in sys.meta_path if getattr(f, 'file', None) != file]
    sys.meta_path.insert(sys.meta_path.index(PathFinder), finder)
    return finder
";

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
