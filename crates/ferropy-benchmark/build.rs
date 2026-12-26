//! Match `PyO3`'s `Py_3_*` cfgs, let the benchmarks find the interpreter
//! library that `PyO3` links, and emit the benchmarked programs with ferropy
//! into `OUT_DIR`, so the benchmarks run the code that ferropy emits today.
//! Native programs are emitted for the default release as libraries, whose `__main__`
//! blocks do not run. The mixed program is emitted for the release of the
//! interpreter that `PyO3` links, which compiles its references.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

use ruff_db::system::SystemPath;

use ferropy::{
    Release, build,
    codegen::{self, Crate},
    diagnostics::OutputFormat,
};

const NATIVE: [&str; 7] = [
    "numeric",
    "calls",
    "strings",
    "containers",
    "lists",
    "arguments",
    "sets",
];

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
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let manifest = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let programs = manifest.join("programs");
    let native: Release = ferropy::DEFAULT_PYTHON_RELEASE.parse().unwrap();
    for name in NATIVE {
        let path = programs.join(format!("{name}.py"));
        println!("cargo::rerun-if-changed={}", path.display());
        let code = codegen::emit_rust(
            system(&path),
            Some(native),
            OutputFormat::Concise,
            Crate::Library,
        )
        .unwrap();
        fs::write(out.join(format!("{name}.rs")), code).unwrap();
    }

    let python = pyo3_build_config::get();
    let interpreter = python
        .executable()
        .expect("PyO3 found no interpreter to emit the mixed program for");
    assert!(
        !python.is_free_threaded(),
        "the mixed benchmark needs a CPython with the GIL"
    );
    let version = python.version();
    let release: Release = format!("{}.{}", version.major, version.minor)
        .parse()
        .unwrap();
    let path = manifest.join("benches/mixed.py");
    println!("cargo::rerun-if-changed={}", path.display());
    build::emit_mixed(
        system(&path),
        release,
        Path::new(interpreter),
        &out.join("mixed"),
    )
    .unwrap();
}

fn system(path: &Path) -> &SystemPath {
    SystemPath::from_std_path(path).unwrap()
}
