use std::path::Path;

use anyhow::{Context, Result};
use cbindgen::{Builder, Config, DocumentationLength, Language, Layout};

pub(super) fn generate(source: &Path, name: &str) -> Result<Vec<u8>> {
    let prefix = format!("FERROPY_{}", name.to_ascii_uppercase());
    let mut config = Config {
        language: Language::C,
        cpp_compat: true,
        usize_is_size_t: true,
        documentation_length: DocumentationLength::Short,
        include_guard: Some(format!("FERROPY_{name}_H")),
        header: Some(format!(
            "/* {name}: native C ABI, without CPython.\n\
             * Symbols are ferropy_{name}_<Python function name>.\n\
             * double is Python float; bool is Python bool; int64_t is Python int.\n\
             * A str argument is a UTF-8 pointer and byte length. The caller owns the bytes,\n\
             * which need no NUL and are copied before Python runs. Embedded NULs are allowed.\n\
             * A null pointer with length zero is the empty string. A null pointer with a\n\
             * nonzero length, a length above PTRDIFF_MAX, or invalid UTF-8 returns\n\
             * {prefix}_INVALID_ARGUMENT, and Python does not run.\n\
             * A str result is written to a Ferropy_{name}_String the caller owns. OK writes the\n\
             * text and a trailing NUL; required is the byte length plus one. Text that does not fit\n\
             * returns {prefix}_BUFFER_TOO_SMALL with required set, and the buffer is untouched.\n\
             * The library then keeps the text for this thread until\n\
             * ferropy_{name}_take_string copies it, or until this thread calls any other\n\
             * exported function, even with invalid arguments. Calling the function again\n\
             * repeats its side effects; take_string does not run Python. It is declared\n\
             * only if a function returns str or an optional str.\n\
             * An optional argument is a bool flag, then its value. A false flag means None:\n\
             * the value, pointer and length are then ignored and not checked.\n\
             * An optional result is a bool *has_result, then the result. OK writes the flag\n\
             * with the result, or with false for None. A string result that does not fit also\n\
             * sets it. Other statuses leave both untouched.\n\
             * An argument with a default has a bool given_ flag before it. A false given_ flag\n\
             * means the default that Python evaluated when it defined the function: the rest of\n\
             * the argument is then ignored and not checked. An optional argument whose default is\n\
             * written as None has no given_ flag, because a false has_ flag already means None.\n\
             * Arguments without a default are required. No allocation or runtime value is transferred.\n\
             * The first calling thread owns the module. Other threads receive\n\
             * {prefix}_EXCEPTION with RuntimeError, even after that thread exits.\n\
             * Keep the library loaded while its calling threads remain alive.\n\
             * Non-null has_result, result and error pointers must address writable, aligned storage.\n\
             * Initialize error buffer/capacity fields; nonzero capacity requires that many\n\
             * writable bytes. Result, descriptor and buffer regions must not overlap.\n\
             * A null error pointer discards details; zero capacity permits a null buffer.\n\
             * On failure, required includes the trailing NUL; short buffers receive a UTF-8\n\
             * prefix without splitting characters.\n\
             * Only OK writes a result, except that a string result that does not fit reports its size.\n\
             * Conversion errors occur after Python executes,\n\
             * including side effects. A result outside int64_t is never truncated.\n\
             * Integers and booleans are never converted to one another or to float.\n\
             */"
        )),
        ..Config::default()
    };
    config.function.args = Layout::Vertical;
    config
        .export
        .rename
        .insert("AbiError".into(), format!("Ferropy_{name}_Error"));
    config.export.include.push("AbiError".into());
    config
        .export
        .rename
        .insert("AbiString".into(), format!("Ferropy_{name}_String"));
    for status in [
        "OK",
        "EXCEPTION",
        "PANIC",
        "INVALID_ARGUMENT",
        "CONVERSION_ERROR",
        "BUFFER_TOO_SMALL",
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
