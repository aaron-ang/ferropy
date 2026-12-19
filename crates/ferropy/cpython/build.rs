//! Configure the crate for the interpreter that `PyO3` builds against: its
//! release as `Py_3_*` cfgs, and the shared libpython that the tests and
//! benchmarks link. `FERROPY_TEST_PYTHON=none` compiles the tests out, as it
//! skips ferropy's other tests that run `CPython`.
//!
//! On Windows, `pyo3-ffi` links libpython through `raw-dylib` and names the
//! DLL in a cfg. The crate's own C API declarations need the same, so this
//! names the DLL in `python_dll`.

use std::env;

// The DLLs that the crate's declarations can link, which must match the
// list in `capi.rs`.
const DLLS: &[&str] = &[
    "python311",
    "python311_d",
    "python312",
    "python312_d",
    "python313",
    "python313_d",
    "python314",
    "python314_d",
    "python314t",
    "python314t_d",
    "python315",
    "python315_d",
    "python315t",
    "python315t_d",
];

fn main() {
    pyo3_build_config::use_pyo3_cfgs();
    pyo3_build_config::add_libpython_rpath_link_args();
    pyo3_build_config::add_python_framework_link_args();
    println!("cargo::rerun-if-env-changed=FERROPY_TEST_PYTHON");
    println!("cargo::rustc-check-cfg=cfg(no_python)");
    if env::var("FERROPY_TEST_PYTHON").is_ok_and(|python| python == "none") {
        println!("cargo::rustc-cfg=no_python");
    }
    let values = DLLS
        .iter()
        .map(|dll| format!("\"{dll}\""))
        .collect::<Vec<_>>();
    println!(
        "cargo::rustc-check-cfg=cfg(python_dll, values({}))",
        values.join(", ")
    );
    if env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "windows") {
        let config = pyo3_build_config::get();
        let dll = config.lib_name().unwrap_or_default();
        assert!(DLLS.contains(&dll), "no declarations link {dll:?}");
        println!("cargo::rustc-cfg=python_dll=\"{dll}\"");
    }
}
