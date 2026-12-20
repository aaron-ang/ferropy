//! Native bodies of a mixed binary, which the build script emits for
//! `mixed.py`, attached to the functions that `CPython` defines from it and
//! called from `CPython`.

use pyo3::{
    Bound, Python, ffi,
    sync::PyOnceLock,
    types::{PyAnyMethods as _, PyDict, PyDictMethods as _, PyList},
};

use ferropy_cpython::{define, functions};

#[allow(warnings, clippy::all, clippy::pedantic, clippy::absolute_paths)]
mod mixed {
    include!(concat!(env!("OUT_DIR"), "/mixed/main.rs"));

    pub(super) fn functions() -> &'static [ferropy_host::Function] {
        &FUNCTIONS
    }
}

const SOURCE: &str = include_str!("mixed.py");

fn main() {
    Python::initialize();
    divan::main();
}

/// A thousand calls of `add` with int arguments from a `CPython` loop:
/// binding the arguments, entering the native body and boxing the result.
#[divan::bench]
fn call(bencher: divan::Bencher) {
    Python::attach(|py| {
        let globals = module(py);
        let builtins = py.import("builtins").unwrap();
        let code = builtins
            .getattr("compile")
            .unwrap()
            .call1(("for i in range(1000):\n    add(i, 1)\n", "bench.py", "exec"))
            .unwrap();
        let exec = builtins.getattr("exec").unwrap();
        bencher.bench_local(|| exec.call1((&code, &globals)).unwrap());
    });
}

/// One call of `total`, whose native body iterates a list of 10,000 ints
/// and sums them.
#[divan::bench]
fn sum_list(bencher: divan::Bencher) {
    Python::attach(|py| {
        let globals = module(py);
        let total = globals.get_item("total").unwrap().unwrap();
        let xs = PyList::new(py, (0..10_000i64).map(|i| i % 1000)).unwrap();
        bencher.bench_local(|| total.call1((&xs,)).unwrap());
    });
}

static FUNCTIONS: PyOnceLock<Vec<functions::Function>> = PyOnceLock::new();

// Define `SOURCE` in a new module whose typed functions run their native
// bodies, as the binary's host does, and check that calls reach them.
fn module(py: Python<'_>) -> Bound<'_, PyDict> {
    let table = FUNCTIONS.get_or_init(py, || {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/benches");
        mixed::functions()
            .iter()
            .map(|function| function.under(root))
            .collect()
    });
    assert!(
        functions::attach(py, table),
        "calls from Python cannot reach native entries on this interpreter"
    );
    let globals = PyDict::new(py);
    define(&globals, table[0].filename, 1, SOURCE, 0).unwrap();
    for function in table {
        let object = globals.get_item(function.qualname).unwrap().unwrap();
        // SAFETY: `define` bound a function object to the name.
        let vectorcall = unsafe { (*object.as_ptr().cast::<ffi::PyFunctionObject>()).vectorcall };
        assert_eq!(
            vectorcall.map(|entry| entry as usize),
            Some(function.entry as usize),
            "{} runs its source",
            function.qualname
        );
    }
    globals
}
