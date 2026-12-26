//! Match `PyO3`'s `Py_3_*` cfgs and linked interpreter for tests.
//! On Windows, match `pyo3-ffi`'s raw-dylib name through `python_dll`.
//! `FERROPY_TEST_PYTHON=none` disables interpreter tests.

use std::env;

include!("src/dlls.rs");

macro_rules! dll_names {
    ($($dll:literal),*;) => {
        const DLLS: &[&str] = &[$($dll),*];
    };
}
python_dlls!(dll_names);

fn main() {
    pyo3_build_config::use_pyo3_cfgs();
    pyo3_build_config::add_libpython_rpath_link_args();
    // PyO3 passes the linker an empty rpath when the prefix is empty.
    if pyo3_build_config::get()
        .python_framework_prefix()
        .is_some_and(|prefix| !prefix.is_empty())
    {
        pyo3_build_config::add_python_framework_link_args();
    }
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
