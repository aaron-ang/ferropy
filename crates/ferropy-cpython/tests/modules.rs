//! A module whose top level runs natively must import as its source would,
//! and the definitions it runs from source must match the source's own.

#![cfg(not(no_python))]

mod support;

use std::ffi::{CString, c_int};

use indoc::indoc;
use pyo3::{
    Bound, PyResult, Python,
    exceptions::PyValueError,
    types::{PyAnyMethods as _, PyDict, PyDictMethods as _, PyModule, PyModuleMethods as _},
};

use ferropy_cpython::{define, finder};

// `f` starts on line 3 of `native.py`.
const NATIVE: &str = indoc! {"
    x = 'source'

    def f():
        return 1 / 0
"};
const F: &str = indoc! {"
    def f():
        return 1 / 0
"};

fn native(module: &Bound<'_, PyModule>) -> PyResult<()> {
    let globals = module.dict();
    globals.set_item("x", "native")?;
    let file: String = module.getattr("__file__")?.extract()?;
    define(&globals, &file, 3, F, 0)
}

fn sub(module: &Bound<'_, PyModule>) -> PyResult<()> {
    module.dict().set_item("x", "native")
}

fn broken(_: &Bound<'_, PyModule>) -> PyResult<()> {
    Err(PyValueError::new_err("broken"))
}

static MODULES: [finder::Module; 3] = [
    finder::Module {
        name: "native",
        exec: native,
    },
    finder::Module {
        name: "pkg.sub",
        exec: sub,
    },
    finder::Module {
        name: "broken",
        exec: broken,
    },
];

fn run(py: Python<'_>, globals: &Bound<'_, PyDict>, code: &str) -> String {
    py.run(&CString::new(code).unwrap(), Some(globals), None)
        .unwrap();
    globals.get_item("result").unwrap().unwrap().to_string()
}

#[test]
fn native_modules_import_as_their_source_would() {
    support::python(|py| {
        let globals = PyDict::new(py);
        globals.set_item("native_source", NATIVE).unwrap();
        // The program's modules come from a zip archive, as in a binary.
        run(
            py,
            &globals,
            indoc! {r"
                import os, sys, tempfile, zipfile
                archive = os.path.join(tempfile.mkdtemp(), 'program.zip')
                with zipfile.ZipFile(archive, 'w') as z:
                    for name, text in [
                        ('native.py', native_source),
                        ('plain.py', 'x = \'source\'\n'),
                        ('pkg/__init__.py', ''),
                        ('pkg/sub.py', 'x = \'source\'\n'),
                        ('broken.py', 'x = \'source\'\n'),
                    ]:
                        z.writestr(name, text)
                sys.path.insert(0, archive)
                result = None
            "},
        );
        finder::install(py, &MODULES).unwrap();

        let result = run(
            py,
            &globals,
            indoc! {r"
                import native, plain, pkg.sub
                result = (
                    native.x, plain.x, pkg.sub.x,
                    type(native.__loader__).__name__,
                    native.__spec__.loader is native.__loader__,
                    native.__file__ == os.path.join(archive, 'native.py'),
                    native.f.__code__.co_filename == native.__file__,
                    native.f.__code__.co_firstlineno,
                )
            "},
        );
        assert_eq!(
            result,
            "('native', 'source', 'native', 'zipimporter', True, True, True, 3)"
        );

        // Tracebacks find the source of what the native top level defined.
        let result = run(
            py,
            &globals,
            indoc! {r"
                import traceback
                try:
                    native.f()
                except ZeroDivisionError:
                    lines = traceback.format_exc().splitlines()
                    result = any(line.strip() == 'return 1 / 0' for line in lines)
            "},
        );
        assert_eq!(result, "True");

        // A module whose top level raised is gone, its traceback holds no
        // frames of importlib, and a reload runs the native top level again.
        let result = run(
            py,
            &globals,
            indoc! {r"
                import importlib
                try:
                    import broken
                except ValueError as error:
                    raised = str(error)
                    lines = traceback.format_exc().splitlines()
                    frames = [line for line in lines if line.lstrip().startswith('File ')]
                native.x = 'changed'
                importlib.reload(native)
                result = (raised, len(frames), 'broken' in sys.modules, native.x)
            "},
        );
        assert_eq!(result, "('broken', 1, False, 'native')");

        // A spec's loader answers as the source's loader does.
        let result = run(
            py,
            &globals,
            indoc! {"
                import importlib.util
                loader = importlib.util.find_spec('native').loader
                result = (loader.get_source('native') == native_source, loader.is_package('native'))
            "},
        );
        assert_eq!(result, "(True, False)");
    });
}

#[test]
fn definitions_compile_with_their_module_future_flags() {
    support::python(|py| {
        let globals = PyDict::new(py);
        let source = indoc! {"
            def g(x: undefined) -> int:
                return x
        "};
        let annotations: c_int = py
            .import("__future__")
            .unwrap()
            .getattr("annotations")
            .unwrap()
            .getattr("compiler_flag")
            .unwrap()
            .extract()
            .unwrap();
        define(&globals, "module.py", 7, source, annotations).unwrap();
        let result = run(
            py,
            &globals,
            "result = (g.__annotations__, g.__code__.co_firstlineno, g.__module__)",
        );
        assert_eq!(result, "({'x': 'undefined', 'return': 'int'}, 7, None)");
    });
}
