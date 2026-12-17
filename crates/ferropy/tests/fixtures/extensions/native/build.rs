//! Link the helper library from `FIXTURE_HELPER_DIR`, and find it at run
//! time where the platform's wheel repair tool puts it: `fixture.libs`
//! beside the package (auditwheel and delvewheel) or `fixture/.dylibs`
//! (delocate). Windows finds it through `os.add_dll_directory`.

use std::env;

fn main() {
    println!("cargo::rerun-if-env-changed=FIXTURE_HELPER_DIR");
    let helper = env::var("FIXTURE_HELPER_DIR").unwrap();
    println!("cargo::rustc-link-search=native={helper}");
    match env::var("CARGO_CFG_TARGET_OS").unwrap().as_str() {
        "windows" => println!("cargo::rustc-link-lib=dylib=fixture_helper.dll"),
        "macos" => {
            println!("cargo::rustc-link-lib=dylib=fixture_helper");
            println!("cargo::rustc-cdylib-link-arg=-Wl,-rpath,@loader_path/.dylibs");
        }
        _ => {
            println!("cargo::rustc-link-lib=dylib=fixture_helper");
            println!("cargo::rustc-cdylib-link-arg=-Wl,-rpath,$ORIGIN/../fixture.libs");
        }
    }
    pyo3_build_config::add_extension_module_link_args();
    pyo3_build_config::use_pyo3_cfgs();
}
