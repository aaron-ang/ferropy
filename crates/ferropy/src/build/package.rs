mod cdylib;

use std::{
    fmt::Write as _,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use syn::Ident;

use crate::{RUST_EDITION, codegen::Crate};

use super::embedded;

pub(super) fn write(dir: &Path, name: &str, code: &str, runtime: &Path, kind: Crate) -> Result<()> {
    let src = prepare(dir)?;
    let (manifest, root) = match kind {
        Crate::Binary => (binary_manifest(dir, name, runtime)?, "main.rs"),
        Crate::Library | Crate::CLibrary => (library_manifest(name, runtime)?, "lib.rs"),
    };
    write_if_changed(&dir.join("Cargo.toml"), &manifest)?;
    write_if_changed(&src.join(root), code)
}

pub(super) fn write_cdylib(
    dir: &Path,
    name: &str,
    code: &str,
    dependencies: &toml::Table,
    build_dependencies: Option<&toml::Table>,
) -> Result<()> {
    let src = prepare(dir)?;
    let manifest = cdylib::manifest(dir, name, dependencies, build_dependencies)?;
    write_if_changed(&dir.join("Cargo.toml"), manifest)?;
    write_if_changed(&src.join("lib.rs"), code)
}

pub(super) fn write_python(
    dir: &Path,
    name: &str,
    code: &str,
    cpython: &Path,
    build_script: &str,
) -> Result<()> {
    let cpython = runtime_path(cpython)?;
    let manifest: toml::Table = embedded::CPYTHON.manifest.parse()?;
    let mut pyo3 = manifest["dependencies"]["pyo3"].clone();
    pyo3["features"] = toml::Value::Array(["extension-module", "macros"].map(Into::into).to_vec());
    let dependencies = toml::toml! {
        "ferropy-cpython" = { path = (cpython), features = ["extension"] }
        pyo3 = (pyo3)
    };
    let build_dependencies = manifest["build-dependencies"].as_table().unwrap();
    write_cdylib(dir, name, code, &dependencies, Some(build_dependencies))?;
    write_if_changed(&dir.join("build.rs"), build_script)
}

pub(super) fn write_c_abi(dir: &Path, name: &str, code: &str, runtime: &Path) -> Result<()> {
    let runtime = runtime_path(runtime)?;
    let dependencies = toml::toml! {
        "ferropy-runtime" = { path = (runtime), "default-features" = false }
    };
    write_cdylib(dir, name, code, &dependencies, None)?;
    if cfg!(target_os = "macos") {
        // Programs find the library through their own search paths. Cargo's
        // `rpath` names it the same way, but also records the toolchain's
        // directory.
        let argument = format!("-Wl,-install_name,@rpath/lib{}.dylib", crate_name(name));
        let script = format!(
            "fn main() {{\n    println!(\"cargo::rustc-cdylib-link-arg={argument}\");\n}}\n"
        );
        write_if_changed(&dir.join("build.rs"), script)?;
    }
    Ok(())
}

fn prepare(dir: &Path) -> Result<PathBuf> {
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
    Ok(src)
}

fn runtime_path(runtime: &Path) -> Result<toml::Value> {
    let runtime = runtime
        .to_str()
        .with_context(|| format!("{} is not valid UTF-8", runtime.display()))?;
    Ok(toml::Value::String(runtime.to_owned()))
}

/// Write the package of a mixed program to `dir`: `code` is its `main.rs`,
/// which calls the host library at `host` and the `cpython` crate at
/// `cpython`, and includes the code of each native definition from
/// `references` and where its body's operations are in it from `sites`.
pub(super) fn write_mixed(
    dir: &Path,
    name: &str,
    code: &str,
    references: &[Vec<u8>],
    sites: &[String],
    host: &Path,
    cpython: &Path,
) -> Result<()> {
    let src = dir.join("src");
    fs::create_dir_all(&src)
        .with_context(|| format!("cannot create the build directory {}", dir.display()))?;
    let package_name = package_name(dir, name)?;
    let build = runtime_path(&host.join("build.rs"))?;
    let host = runtime_path(host)?;
    let cpython = runtime_path(cpython)?;
    // The host's build script links CPython for the host's own binary only,
    // so the program runs it too. Its build dependencies are the host's.
    // `ferropy_cpython::guard` catches a panic in native code to end the
    // process through `Py_FatalError`, which needs unwinding.
    let host_manifest: toml::Table = embedded::HOST.manifest.parse()?;
    let pyo3 = &host_manifest["dependencies"]["pyo3"];
    let mut build_dependencies = String::new();
    for (name, value) in host_manifest["build-dependencies"].as_table().unwrap() {
        writeln!(build_dependencies, "{name} = {value}")?;
    }
    let manifest = format!(
        "[package]
name = \"{package_name}\"
edition = \"{RUST_EDITION}\"
publish = false
build = {build}

[dependencies]
ferropy-cpython = {{ path = {cpython} }}
ferropy-host = {{ path = {host} }}
pyo3 = {pyo3}

[build-dependencies]
{build_dependencies}
[lints.rust]
warnings = \"allow\"

[profile.release]
panic = \"unwind\"

[workspace]
"
    );
    write_if_changed(&dir.join("Cargo.toml"), &manifest)?;
    write_native(&src, code, references, sites)
}

/// Write the sources of a mixed program's crate to `src`: `code` is its
/// `main.rs`, `references` the code of each native definition, and `sites`
/// the traceback sites of each definition's native body.
pub(super) fn write_native(
    src: &Path,
    code: &str,
    references: &[Vec<u8>],
    sites: &[String],
) -> Result<()> {
    fs::create_dir_all(src).with_context(|| format!("cannot create {}", src.display()))?;
    write_numbered(&src.join("references"), references)?;
    write_numbered(&src.join("sites"), sites)?;
    write_if_changed(&src.join("main.rs"), code)
}

fn write_numbered(dir: &Path, files: &[impl AsRef<[u8]>]) -> Result<()> {
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    for (index, file) in files.iter().enumerate() {
        write_if_changed(&dir.join(index.to_string()), file)?;
    }
    let entries = fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))?;
    for entry in entries {
        let entry = entry.with_context(|| format!("cannot read {}", dir.display()))?;
        let stale = entry
            .file_name()
            .to_str()
            .and_then(|name| name.parse::<usize>().ok())
            .is_none_or(|index| index >= files.len());
        if stale {
            fs::remove_file(entry.path())
                .with_context(|| format!("cannot remove {}", entry.path().display()))?;
        }
    }
    Ok(())
}

// Programs share a target directory, so each package name is unique to its
// build directory, however the path to it is spelled. The name is ASCII, so
// it needs no TOML escaping.
fn package_name(dir: &Path, name: &str) -> Result<String> {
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
    Ok(format!("{package_name}-{hash:016x}"))
}

fn binary_manifest(dir: &Path, name: &str, runtime: &Path) -> Result<String> {
    let package_name = package_name(dir, name)?;
    let runtime = runtime_path(runtime)?;
    // Lints in generated code are not the user's to fix. A panic is a
    // ferropy bug, never a Python exception, and nothing catches it, so
    // release builds abort instead of unwinding, which makes them faster.
    // The empty workspace keeps the package standalone inside another Cargo
    // workspace.
    Ok(format!(
        "[package]
name = \"{package_name}\"
edition = \"{RUST_EDITION}\"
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

// Cargo ignores a dependency's profile, so the manifest sets none, and the
// linking program chooses the global allocator. The runtime path points into
// ferropy's target directory, which must stay in place.
fn library_manifest(name: &str, runtime: &Path) -> Result<String> {
    let crate_name = crate_name(name);
    let runtime = runtime_path(runtime)?;
    Ok(format!(
        "[package]
name = \"{crate_name}\"
edition = \"{RUST_EDITION}\"
publish = false

[dependencies]
ferropy-runtime = {{ path = {runtime}, default-features = false }}

[lints.rust]
warnings = \"allow\"

[workspace]
"
    ))
}

fn crate_name(name: &str) -> String {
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
    crate_name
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
pub(super) fn write_if_changed(path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
    let contents = contents.as_ref();
    if fs::read(path).is_ok_and(|current| current == contents) {
        return Ok(());
    }
    super::replace::file(path, |temporary| temporary.write_all(contents))
        .with_context(|| format!("cannot write {}", path.display()))
}

#[cfg(test)]
mod tests;
