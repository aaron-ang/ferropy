//! Build a program the strict gate rejects into one binary that runs it in
//! an embedded `CPython` interpreter.
//!
//! The host, a small Rust binary that links `CPython` statically, is built
//! once per `CPython` build and cached. Each program then copies the host and
//! appends a zip archive of its modules and the standard library, so no
//! program compiles any Rust.

mod bundle;
mod distribution;

pub(super) use self::bundle::MISSING;

use std::{
    env, fs,
    path::{Path, PathBuf},
    process::{self, Command},
    str,
};

use anyhow::{Context, Result, bail};

use self::distribution::Python;
use super::{Profile, cargo, embedded, package};
use crate::codegen::Sources;

/// Write the program `sources` describes to `output`, as a copy of the host
/// for its release with its archive appended.
pub(super) fn build(sources: &Sources, target: &Path, output: &Path) -> Result<()> {
    let python = distribution::fetch(sources.python)?;
    let host = host(&python, target)?;
    let archive = bundle::archive(sources, &python.dir)?;
    let mut binary = fs::read(&host).with_context(|| format!("cannot read {}", host.display()))?;
    binary.extend_from_slice(&archive);
    // Replace the output rather than rewrite it, since a running copy keeps
    // the old file open for execution.
    let temporary = output.with_extension(format!("{}.tmp", process::id()));
    let written = fs::write(&temporary, binary)
        .map_err(anyhow::Error::from)
        .and_then(|()| executable(&temporary))
        .and_then(|()| Ok(fs::rename(&temporary, output)?));
    if written.is_err() {
        fs::remove_file(&temporary).ok();
    }
    written.with_context(|| format!("cannot write {}", output.display()))
}

// Build the host against `python`. Each CPython build has its own target
// directory, so switching releases rebuilds nothing.
fn host(python: &Python, target: &Path) -> Result<PathBuf> {
    llvm(&python.dir)?;
    let parent = target.join("ferropy");
    fs::create_dir_all(&parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let crate_dir = embedded::HOST.install(&parent)?;
    let config = python.dir.join("pyo3-config.txt");
    // Cargo reruns PyO3's build scripts, and relinks CPython, whenever the
    // file changes.
    package::write_if_changed(&config, &pyo3_config(&python.dir)?)?;
    let host_target = parent.join("hosts").join(&python.name);
    cargo::build(
        &crate_dir,
        &host_target,
        Profile::Release,
        &[
            ("PYO3_CONFIG_FILE", config.as_os_str()),
            ("FERROPY_PYTHON_DIST", python.dir.as_os_str()),
        ],
    )?
    .context("Cargo did not report the host's executable")
}

// PyO3 reads the interpreter's configuration from this file instead of
// running an interpreter. The host's build script links CPython itself.
fn pyo3_config(python: &Path) -> Result<String> {
    let metadata: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(python.join("PYTHON.json"))?)?;
    let version = metadata["python_major_minor_version"]
        .as_str()
        .context("PYTHON.json names no version")?;
    Ok(format!(
        "implementation=CPython\nversion={version}\nshared=false\nabi3=false\n\
         lib_name=python{version}\npointer_width=64\nbuild_flags=\n\
         suppress_build_script_link_lines=true\n"
    ))
}

// CPython's objects are LLVM bitcode, which only an LLVM as new as the one
// that wrote them can read. Rust links them with its own lld.
fn llvm(python: &Path) -> Result<()> {
    let metadata: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(python.join("PYTHON.json"))?)?;
    let library = python.join(
        metadata["build_info"]["core"]["static_lib"]
            .as_str()
            .context("PYTHON.json names no static library")?,
    );
    let bytes = fs::read(&library).with_context(|| format!("cannot read {}", library.display()))?;
    let marker = b"clang version ";
    let Some(start) = bytes
        .windows(marker.len())
        .position(|window| window == marker)
    else {
        return Ok(());
    };
    let built = major(&bytes[start + marker.len()..]);
    let rustc = env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(&rustc)
        .arg("-vV")
        .output()
        .context("cannot run rustc")?;
    let rust = String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("LLVM version: "))
        .and_then(|version| major(version.as_bytes()));
    match (built, rust) {
        (Some(built), Some(rust)) if rust < built => bail!(
            "the embedded interpreter's CPython was compiled with LLVM {built}, but this Rust \
             uses LLVM {rust}, which cannot link it; update Rust with `rustup update`"
        ),
        _ => Ok(()),
    }
}

fn major(version: &[u8]) -> Option<u32> {
    let digits = version
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    str::from_utf8(&version[..digits]).ok()?.parse().ok()
}

#[cfg(unix)]
fn executable(path: &Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
        .with_context(|| format!("cannot make {} executable", path.display()))
}

#[cfg(not(unix))]
fn executable(_: &Path) -> Result<()> {
    Ok(())
}
