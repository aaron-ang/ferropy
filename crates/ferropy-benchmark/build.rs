//! Match `PyO3`'s `Py_3_*` cfgs and let the benchmarks find the interpreter
//! library that `PyO3` links.

fn main() {
    pyo3_build_config::use_pyo3_cfgs();
    pyo3_build_config::add_libpython_rpath_link_args();
    pyo3_build_config::add_python_framework_link_args();
}
