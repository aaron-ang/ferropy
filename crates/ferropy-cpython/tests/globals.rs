#![cfg(not(no_python))]

mod support;

use pyo3::{
    Bound, PyAny, PyErr, Python,
    exceptions::PyModuleNotFoundError,
    types::{
        PyAnyMethods as _, PyDict, PyDictMethods as _, PyModule, PyModuleMethods as _,
        PyTypeMethods as _,
    },
};

use ferropy_cpython::{Global, builtins};

static X: Global = Global::new("x");
static LEN: Global = Global::new("len");
static MISSING: Global = Global::new("missing");

fn module(py: Python<'_>) -> Bound<'_, PyDict> {
    let globals = PyDict::new(py);
    py.run(c"x = 1", Some(&globals), None).unwrap();
    globals
}

#[test]
fn reads_see_rebinding() {
    support::python(|py| {
        let globals = module(py);
        let builtins = builtins(&globals).unwrap();
        let read = |global: &Global, globals| global.load(globals, &builtins).unwrap().to_string();
        assert_eq!(read(&X, &globals), "1");
        globals.set_item("x", 2).unwrap();
        assert_eq!(read(&X, &globals), "2");
        let other = module(py);
        other.set_item("x", 3).unwrap();
        assert_eq!(read(&X, &other), "3");
        assert_eq!(read(&X, &globals), "2");

        // A builtin, then a global that shadows it, then a rebound builtin.
        assert_eq!(read(&LEN, &globals), "<built-in function len>");
        globals.set_item("len", "shadow").unwrap();
        assert_eq!(read(&LEN, &globals), "shadow");
        globals.del_item("len").unwrap();
        let module = PyModule::import(py, "builtins").unwrap();
        let len = module.getattr("len").unwrap();
        module.setattr("len", "rebound").unwrap();
        assert_eq!(read(&LEN, &globals), "rebound");
        module.setattr("len", len).unwrap();
        assert_eq!(read(&LEN, &globals), "<built-in function len>");
    });
}

#[test]
fn missing_names_raise_cpythons_name_error() {
    support::python(|py| {
        let globals = module(py);
        let actual = MISSING
            .load(&globals, &builtins(&globals).unwrap())
            .unwrap_err();
        let expected = py.eval(c"missing", Some(&globals), None).unwrap_err();
        let describe = |err: &PyErr| {
            let value = err.value(py);
            format!(
                "{} {} {}",
                value.get_type(),
                value,
                value.getattr("name").unwrap()
            )
        };
        assert_eq!(describe(&actual), describe(&expected));
    });
}

#[test]
fn builtins_come_from_the_globals() {
    support::python(|py| {
        let globals = module(py);
        let custom = PyDict::new(py);
        custom.set_item("len", "custom").unwrap();
        globals.set_item("__builtins__", &custom).unwrap();
        assert!(builtins(&globals).unwrap().is(&custom));
        let without = PyDict::new(py);
        let module = PyModule::import(py, "builtins").unwrap();
        assert!(builtins(&without).unwrap().is(module.dict()));
    });
}

#[test]
fn a_lazy_import_resolves_on_read_and_stays_in_the_globals() {
    support::python(|py| {
        if py.version_info() < (3, 15) {
            return;
        }
        let globals = PyDict::new(py);
        py.run(c"lazy import json", Some(&globals), None).unwrap();
        let lazy = globals.get_item("json").unwrap().unwrap();
        assert_eq!(lazy.get_type().name().unwrap().to_string(), "lazy_import");

        let json = read_json(&globals);
        assert_eq!(json.get_type().name().unwrap().to_string(), "module");
        assert!(globals.get_item("json").unwrap().unwrap().is(&json));
        assert!(read_json(&globals).is(&json));
    });
}

#[test]
fn reads_do_not_call_the_import_hook() {
    support::python(|py| {
        let globals = module(py);
        let setup = c"
import builtins

imported = []
original = builtins.__import__

def reject(name, *args, **kwargs):
    imported.append(name)
    if name == 'types':
        raise ImportError(name)
    return original(name, *args, **kwargs)

builtins.__import__ = reject
";
        py.run(setup, Some(&globals), None).unwrap();
        let read = X.load(&globals, &builtins(&globals).unwrap());
        let restore = c"builtins.__import__ = original";
        py.run(restore, Some(&globals), None).unwrap();
        assert_eq!(read.unwrap().to_string(), "1");
        let imported = globals.get_item("imported").unwrap().unwrap();
        assert!(imported.is_empty().unwrap());
    });
}

#[test]
fn a_lazy_import_that_fails_to_resolve_stays_unresolved() {
    support::python(|py| {
        if py.version_info() < (3, 15) {
            return;
        }
        let globals = PyDict::new(py);
        py.run(c"lazy import ferropy_no_such_module", Some(&globals), None)
            .unwrap();
        let module = Global::new("ferropy_no_such_module");
        let error = module
            .load(&globals, &builtins(&globals).unwrap())
            .unwrap_err();
        assert!(error.is_instance_of::<PyModuleNotFoundError>(py));
        let lazy = globals.get_item("ferropy_no_such_module").unwrap().unwrap();
        assert_eq!(lazy.get_type().name().unwrap().to_string(), "lazy_import");
    });
}

#[test]
fn a_lazy_import_keeps_a_name_that_the_import_changes() {
    support::python(|py| {
        if py.version_info() < (3, 15) {
            return;
        }
        let globals = PyDict::new(py);
        py.run(
            c"
import sys
from importlib.abc import Loader
from importlib.machinery import ModuleSpec

class Finder:
    @staticmethod
    def find_spec(name, path, target=None):
        if name in ('ferropy_rebinds', 'ferropy_deletes'):
            return ModuleSpec(name, Importer())

class Importer(Loader):
    def exec_module(self, module):
        if module.__name__ == 'ferropy_rebinds':
            namespace['ferropy_rebinds'] = 'changed'
        else:
            del namespace['ferropy_deletes']

namespace = globals()
sys.meta_path.append(Finder)
lazy import ferropy_rebinds
lazy import ferropy_deletes
",
            Some(&globals),
            None,
        )
        .unwrap();
        let builtins = builtins(&globals).unwrap();
        for (name, after) in [
            ("ferropy_rebinds", Some("changed")),
            ("ferropy_deletes", None),
        ] {
            let module = Global::new(name).load(&globals, &builtins).unwrap();
            assert_eq!(module.get_type().name().unwrap().to_string(), "module");
            let left = globals.get_item(name).unwrap();
            assert_eq!(left.map(|value| value.to_string()).as_deref(), after);
        }
        py.run(c"sys.meta_path.remove(Finder)", Some(&globals), None)
            .unwrap();
    });
}

#[test]
fn a_lazy_import_in_the_builtins_resolves_there() {
    support::python(|py| {
        if py.version_info() < (3, 15) {
            return;
        }
        let builtins = PyDict::new(py);
        py.run(c"lazy import json", Some(&builtins), None).unwrap();
        let globals = PyDict::new(py);
        let json = Global::new("json").load(&globals, &builtins).unwrap();
        assert_eq!(json.get_type().name().unwrap().to_string(), "module");
        assert!(builtins.get_item("json").unwrap().unwrap().is(&json));
        assert!(globals.get_item("json").unwrap().is_none());
    });
}

fn read_json<'py>(globals: &Bound<'py, PyDict>) -> Bound<'py, PyAny> {
    Global::new("json")
        .load(globals, &builtins(globals).unwrap())
        .unwrap()
}
