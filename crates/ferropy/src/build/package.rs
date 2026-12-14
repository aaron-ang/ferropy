//! Write a program's Cargo package: its manifest and generated source.

use std::{fs, path::Path, process};

use anyhow::{Context, Result};
use syn::Ident;

use crate::codegen::Crate;

/// Write the package for the program `name`, whose Rust is `code`, to `dir`.
/// It depends on the runtime crate in `runtime`.
pub(super) fn write(dir: &Path, name: &str, code: &str, runtime: &Path, kind: Crate) -> Result<()> {
    let src = dir.join("src");
    fs::create_dir_all(&src)
        .with_context(|| format!("cannot create the build directory {}", dir.display()))?;
    // Keep build directories out of version control, as `.ruff_cache` does.
    // Users may edit the file, so it is written only once.
    if let Some(root) = dir.parent() {
        let ignore = root.join(".gitignore");
        if !ignore.exists() {
            fs::write(&ignore, "*\n")
                .with_context(|| format!("cannot write {}", ignore.display()))?;
        }
    }
    let (manifest, root) = match kind {
        Crate::Binary => (binary_manifest(dir, name, runtime)?, "main.rs"),
        Crate::Library => (library_manifest(name, runtime)?, "lib.rs"),
    };
    write_if_changed(&dir.join("Cargo.toml"), &manifest)?;
    write_if_changed(&src.join(root), code)
}

fn runtime_path(runtime: &Path) -> Result<toml::Value> {
    let runtime = runtime
        .to_str()
        .with_context(|| format!("{} is not valid UTF-8", runtime.display()))?;
    Ok(toml::Value::String(runtime.to_owned()))
}

// Programs share a target directory, so each package name is unique to its
// build directory, however the path to it is spelled. The name is ASCII, so
// it needs no TOML escaping.
fn binary_manifest(dir: &Path, name: &str, runtime: &Path) -> Result<String> {
    let dir =
        dunce::canonicalize(dir).with_context(|| format!("cannot resolve {}", dir.display()))?;
    let hash = fnv1a(dir.as_os_str().as_encoded_bytes());
    let mut package_name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    if !package_name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        package_name.insert(0, 'p');
    }
    let runtime = runtime_path(runtime)?;
    // Lints in generated code are not the user's to fix. A panic is a
    // ferropy bug, never a Python exception, and nothing catches it, so
    // release builds abort instead of unwinding, which makes them faster.
    // The empty workspace keeps the package standalone inside another Cargo
    // workspace.
    Ok(format!(
        "[package]
name = \"{package_name}-{hash:016x}\"
version = \"0.0.0\"
edition = \"2024\"
publish = false

[dependencies]
ferropy-runtime = {{ path = {runtime} }}

[lints.rust]
warnings = \"allow\"

[profile.release]
panic = \"abort\"

[workspace]
"
    ))
}

// The crate is named after the module, with non-ASCII characters, Rust
// keywords and standard crate names changed. Cargo ignores a dependency's
// profile, so the manifest sets none, and the linking program chooses the
// global allocator. The runtime path points into ferropy's target directory,
// which must stay in place.
fn library_manifest(name: &str, runtime: &Path) -> Result<String> {
    let mut crate_name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let reserved = matches!(
        crate_name.as_str(),
        "std" | "core" | "alloc" | "test" | "proc_macro" | "gen"
    );
    if reserved || syn::parse_str::<Ident>(&crate_name).is_err() {
        crate_name.push('_');
    }
    let runtime = runtime_path(runtime)?;
    Ok(format!(
        "[package]
name = \"{crate_name}\"
version = \"0.0.0\"
edition = \"2024\"
publish = false

[dependencies]
ferropy-runtime = {{ path = {runtime}, default-features = false }}

[lints.rust]
warnings = \"allow\"

[workspace]
"
    ))
}

/// The 64-bit FNV-1a hash. Unlike `DefaultHasher`, it stays the same across
/// Rust releases, so a program keeps its package name and Cargo's build cache.
pub(super) fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

// Leave unchanged files alone, so Cargo sees nothing new to rebuild. Write
// through a temporary file, so a concurrent build never reads half a file.
pub(super) fn write_if_changed(path: &Path, contents: &str) -> Result<()> {
    if fs::read_to_string(path).is_ok_and(|current| current == contents) {
        return Ok(());
    }
    let temporary = path.with_extension(format!("{}.tmp", process::id()));
    let written = fs::write(&temporary, contents).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        fs::remove_file(&temporary).ok();
    }
    written.with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests {
    #[test]
    fn fnv1a_matches_the_reference_vectors() {
        assert_eq!(super::fnv1a(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(super::fnv1a(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(super::fnv1a(b"foobar"), 0x8594_4171_f739_67e8);
    }
}
