//! Global reads must see every rebinding at once, as `LOAD_GLOBAL` does.

#![cfg(not(no_python))]

mod support;

use pyo3::{
    Bound, PyErr, Python,
    types::{PyAnyMethods as _, PyDict, PyDictMethods as _, PyModule, PyModuleMethods as _},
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
        // Another module's globals.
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
