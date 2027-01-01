use std::{env, fs};

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=src/interpreter.rs");
    println!("cargo::rerun-if-env-changed=PYO3_CONFIG_FILE");
    println!("cargo::rerun-if-env-changed=PYO3_PYTHON");
    assert!(
        env::var_os("PYO3_CONFIG_FILE").is_none_or(|path| path.is_empty()),
        "PYO3_CONFIG_FILE cannot override the selected extension interpreter"
    );
    let expected = fs::canonicalize(include!("src/interpreter.rs"))
        .expect("the selected Python interpreter is accessible");
    let actual = pyo3_build_config::get()
        .executable()
        .and_then(|path| fs::canonicalize(path).ok());
    assert_eq!(
        actual.as_ref(),
        Some(&expected),
        "Cargo changed the selected Python interpreter; remove target-affecting Cargo environment overrides"
    );
    pyo3_build_config::add_extension_module_link_args();
    if cfg!(target_os = "macos") {
        // The linker would record the path of the build instead.
        let name = env::var("CARGO_PKG_NAME").unwrap();
        println!("cargo::rustc-cdylib-link-arg=-Wl,-install_name,@rpath/{name}.so");
    }
}
