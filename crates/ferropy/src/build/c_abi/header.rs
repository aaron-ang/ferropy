use std::path::Path;

use anyhow::{Context, Result};
use cbindgen::{Builder, Config, Language};

pub(super) fn generate(source: &Path, name: &str) -> Result<Vec<u8>> {
    let prefix = format!("FERROPY_{}", name.to_ascii_uppercase());
    let mut config = Config {
        language: Language::C,
        cpp_compat: true,
        usize_is_size_t: true,
        include_guard: Some(format!("FERROPY_{name}_H")),
        header: Some(format!(
            "/* {name}: native C ABI, without CPython.\n\
             * Symbols are ferropy_{name}_<Python function name>.\n\
             * double is Python float; bool is Python bool. All arguments are required.\n\
             * The first calling thread owns the module. Other threads receive\n\
             * {prefix}_EXCEPTION with RuntimeError, even after that thread exits.\n\
             * Keep the library loaded while its calling threads remain alive.\n\
             */"
        )),
        ..Config::default()
    };
    config
        .export
        .rename
        .insert("AbiError".into(), format!("Ferropy_{name}_Error"));
    config.export.include.push("AbiError".into());
    for status in [
        "OK",
        "EXCEPTION",
        "PANIC",
        "INVALID_ARGUMENT",
        "CONVERSION_ERROR",
    ] {
        let native = format!("ABI_{status}");
        config.export.include.push(native.clone());
        config
            .export
            .rename
            .insert(native, format!("{prefix}_{status}"));
    }
    let bindings = Builder::new()
        .with_config(config)
        .with_src(source)
        .generate()
        .with_context(|| {
            format!(
                "internal error: cannot generate the C header for {}",
                source.display()
            )
        })?;
    let mut header = Vec::new();
    bindings.write(&mut header);
    Ok(header)
}
