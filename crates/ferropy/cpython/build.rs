//! Configure the crate for the interpreter that `PyO3` builds against: its
//! release as `Py_3_*` cfgs, and the shared libpython that the tests and
//! benchmarks link. `FERROPY_TEST_PYTHON=none` compiles the tests out, as it
//! skips ferropy's other tests that run `CPython`.

use std::env;

fn main() {
    pyo3_build_config::use_pyo3_cfgs();
    pyo3_build_config::add_libpython_rpath_link_args();
    pyo3_build_config::add_python_framework_link_args();
    println!("cargo::rerun-if-env-changed=FERROPY_TEST_PYTHON");
    println!("cargo::rustc-check-cfg=cfg(no_python)");
    if env::var("FERROPY_TEST_PYTHON").is_ok_and(|python| python == "none") {
        println!("cargo::rustc-cfg=no_python");
    }
}
