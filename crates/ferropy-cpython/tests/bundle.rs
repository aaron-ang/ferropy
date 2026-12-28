//! A bundled module imports from the finder that the extension installs, with
//! its source from the table, and a new initialization replaces the finder.

#![cfg(all(not(no_python), feature = "extension"))]

mod support;

use pyo3::{
    Bound, PyResult, Python,
    types::{PyAnyMethods as _, PyList, PyListMethods as _, PyModule, PyModuleMethods as _},
};

use ferropy_cpython::bundle::{self, Kind, Module};

const SOURCE: &str = "X = 1\n";

fn exec(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.dict().set_item("X", 1)
}

fn module() -> Module {
    Module {
        name: "helper",
        path: "helper.py",
        kind: Kind::Module(exec),
        source: SOURCE,
    }
}

// An entry whose file lies in a directory that does not exist, so that only
// the table can supply the source. Each test names its own file, because the
// tests of one process share `sys.meta_path`.
fn entry<'py>(
    py: Python<'py>,
    file: &str,
) -> PyResult<(Bound<'py, PyModule>, Bound<'py, PyModule>)> {
    let entry = PyModule::new(py, "app")?;
    let spec = py
        .import("importlib.machinery")?
        .getattr("ModuleSpec")?
        .call1(("app", py.None()))?;
    spec.setattr("origin", file)?;
    entry.setattr("__spec__", spec)?;
    let private = PyModule::new(py, "app")?;
    Ok((entry, private))
}

fn finders(py: Python<'_>, file: &str) -> PyResult<usize> {
    let meta_path = py.import("sys")?.getattr("meta_path")?;
    let meta_path = meta_path.cast::<PyList>()?;
    Ok(meta_path
        .iter()
        .filter(|finder| {
            finder
                .getattr("file")
                .is_ok_and(|value| value.eq(file).unwrap_or(false))
        })
        .count())
}

#[test]
fn source_comes_from_the_table_after_the_cache_is_cleared() {
    support::python(|py| {
        let (entry, private) = entry(py, "/nonexistent-ferropy-dir/source/app.py").unwrap();
        bundle::install(&entry, &private, None, &[module()]).unwrap();
        let linecache = py.import("linecache").unwrap();
        linecache.call_method0("clearcache").unwrap();
        let spec = py
            .import("importlib.util")
            .unwrap()
            .call_method1("find_spec", ("helper",))
            .unwrap();
        let loader = spec.getattr("loader").unwrap();
        let source: String = loader
            .call_method1("get_source", ("helper",))
            .unwrap()
            .extract()
            .unwrap();
        assert_eq!(source, SOURCE);
        let helper = py.import("helper").unwrap();
        assert!(helper.getattr("X").unwrap().eq(1).unwrap());
        py.import("sys")
            .unwrap()
            .getattr("modules")
            .unwrap()
            .del_item("helper")
            .unwrap();
    });
}

#[test]
fn a_new_installation_replaces_the_finder() {
    support::python(|py| {
        let file = "/nonexistent-ferropy-dir/replace/app.py";
        let (entry, private) = entry(py, file).unwrap();
        for _ in 0..2 {
            bundle::install(&entry, &private, None, &[module()]).unwrap();
            assert_eq!(finders(py, file).unwrap(), 1);
        }
    });
}
