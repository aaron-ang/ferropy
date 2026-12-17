//! Name the library `@rpath/libfixture_helper.dylib` on macOS, where the
//! linker would name it by its path in the build directory, so that the
//! extension module that links it finds it through its own run path, as
//! repaired wheels do.

use std::env;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").unwrap() == "macos" {
        println!(
            "cargo::rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libfixture_helper.dylib"
        );
    }
}
