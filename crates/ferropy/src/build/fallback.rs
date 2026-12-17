//! Build a program the strict gate rejects into one binary that runs it in
//! an embedded `CPython` interpreter.
//!
//! The host, a small Rust binary that links `CPython`, is built once per
//! `CPython` build and cached. Each program then copies the host with a zip
//! archive of its modules and the standard library in a section, which the
//! binary unpacks into a cache on its first run, so no program compiles any
//! Rust. Where `CPython` cannot link statically, libpython and the C runtime
//! go beside the binary, and extension modules go in the archive.

mod bundle;
mod distribution;
mod libraries;
mod section;

pub(super) use self::{bundle::MISSING, libraries::copy_all};

use std::{
    ffi::OsStr,
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    process::Command,
    str,
    time::SystemTime,
};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use self::distribution::Python;
use super::{Profile, cargo, embedded, package};
use crate::{codegen::Sources, python_version::Release, third_party::Target};

/// Write the program `sources` describes to `output`, as a copy of the host
/// for its release with its archive in a section.
///
/// Returns the libraries the binary loads from its directory, relative to
/// it, which this places there first.
pub(super) fn build(sources: &Sources, target: &Path, output: &Path) -> Result<Vec<PathBuf>> {
    let python = distribution::fetch(sources.python)?;
    let metadata: Value =
        serde_json::from_str(&fs::read_to_string(python.dir.join("PYTHON.json"))?)
            .context("cannot read PYTHON.json")?;
    let host = host(&python, &metadata, target)?;
    let libraries = libraries::list(&python.dir, &metadata, &sources.files)?;
    libraries::place(&libraries, output.parent().unwrap_or(Path::new("")))?;
    let archive = bundle::archive(sources, &python.dir, &metadata)?;
    super::replace::file(output, |temporary| {
        section::write(&host, &archive, temporary).map_err(io::Error::other)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;

            temporary.set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        Ok(())
    })
    .with_context(|| format!("cannot write {}", output.display()))?;
    Ok(libraries.into_iter().map(|library| library.path).collect())
}

/// Describe the interpreter that runs programs on `release`, as its
/// own `importlib` and `sysconfig` report, downloading its build first if
/// needed. Its `PYTHON.json` can list other extension suffixes than the
/// interpreter tries.
///
/// # Errors
///
/// Returns an error if the build cannot be fetched or its interpreter
/// cannot run.
pub(super) fn target(release: Release) -> Result<Target> {
    let python = distribution::fetch(release)?;
    let metadata: Value =
        serde_json::from_str(&fs::read_to_string(python.dir.join("PYTHON.json"))?)
            .context("cannot read PYTHON.json")?;
    let executable = python.dir.join(
        metadata["python_exe"]
            .as_str()
            .context("PYTHON.json names no interpreter")?,
    );
    let output = Command::new(&executable)
        .args([
            "-I",
            "-S",
            "-c",
            "import importlib.machinery, json, sysconfig\n\
             print(json.dumps([importlib.machinery.EXTENSION_SUFFIXES,\n\
             sysconfig.get_config_var('Py_GIL_DISABLED') == 1]))",
        ])
        .output()
        .with_context(|| format!("cannot run {}", executable.display()))?;
    if !output.status.success() {
        bail!(
            "{} failed: {}",
            executable.display(),
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let (suffixes, free_threaded): (Vec<String>, bool) = serde_json::from_slice(&output.stdout)
        .with_context(|| format!("cannot read what {} reports", executable.display()))?;
    Target::new(
        release.version,
        &executable,
        &libraries::beside(&python.dir, &metadata)?,
        suffixes,
        free_threaded,
    )
}

// Return the host for `python`. Each CPython build has its own target
// directory, so switching releases rebuilds nothing and a new host version
// rebuilds only what changed. A lock keeps concurrent builds with other host
// versions from replacing the executable before it is read.
fn host(python: &Python, metadata: &Value, target: &Path) -> Result<Vec<u8>> {
    llvm(&python.dir, metadata)?;
    let parent = target.join("ferropy");
    let hosts = parent.join("hosts");
    fs::create_dir_all(&hosts).with_context(|| format!("cannot create {}", hosts.display()))?;
    let crate_dir = embedded::HOST.install(&parent)?;
    let host_target = hosts.join(&python.name);
    let lock = hosts.join(format!("{}.lock", python.name));
    let lock = File::create(&lock)
        .and_then(|file| file.lock().map(|()| file))
        .with_context(|| format!("cannot lock {}", lock.display()))?;
    refresh(&crate_dir, &host_target)?;
    // Cargo reruns PyO3's build scripts, and relinks CPython, whenever the
    // file changes. It lives with the host's build rather than in the
    // unpacked CPython, so unpacking the archive again rebuilds nothing.
    fs::create_dir_all(&host_target)
        .with_context(|| format!("cannot create {}", host_target.display()))?;
    let config = host_target.join("pyo3-config.txt");
    package::write_if_changed(&config, &pyo3_config(metadata)?)?;
    let mut variables = vec![
        ("PYO3_CONFIG_FILE", config.as_os_str()),
        ("FERROPY_PYTHON_DIST", python.dir.as_os_str()),
    ];
    // PyO3 links a shared CPython without its import library, which the
    // build lacks, only through raw-dylib.
    if !metadata["build_info"]["core"]["static_lib"].is_string() {
        variables.push(("PYO3_USE_RAW_DYLIB", OsStr::new("1")));
    }
    // Rust's oldest macOS can predate the one CPython was built for.
    if let Some(macos) = metadata["apple_sdk_deployment_target"].as_str() {
        variables.push(("MACOSX_DEPLOYMENT_TARGET", OsStr::new(macos)));
    }
    let host = cargo::build(&crate_dir, &host_target, Profile::Release, &variables)?
        .context("Cargo did not report the host's executable")?;
    record(&crate_dir, &host_target, &host)?;
    let binary = fs::read(&host).with_context(|| format!("cannot read {}", host.display()))?;
    drop(lock);
    Ok(binary)
}

// Cargo rebuilds when sources are newer than its last build, so a host copy
// installed before another copy was built looks up to date. The marker
// names the copy that built the executable last and the executable it
// left, so a copy's sources are touched whenever another copy, or a
// ferropy that wrote no such marker, built the executable since.
const MARKER: &str = "ferropy-host-sources";

fn refresh(crate_dir: &Path, target: &Path) -> Result<()> {
    let last = fs::read_to_string(target.join(MARKER)).unwrap_or_default();
    let executable = last.lines().nth(1).map(Path::new);
    if executable.and_then(|executable| stamp(crate_dir, executable)) == Some(last) {
        return Ok(());
    }
    touch(crate_dir)
}

fn record(crate_dir: &Path, target: &Path, executable: &Path) -> Result<()> {
    let marker = target.join(MARKER);
    let stamp = stamp(crate_dir, executable)
        .with_context(|| format!("cannot read {}", executable.display()))?;
    fs::write(&marker, stamp).with_context(|| format!("cannot write {}", marker.display()))
}

fn stamp(crate_dir: &Path, executable: &Path) -> Option<String> {
    let metadata = fs::metadata(executable).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some(format!(
        "{}\n{}\n{modified}\n{}\n",
        crate_dir.display(),
        executable.display(),
        metadata.len()
    ))
}

fn touch(dir: &Path) -> Result<()> {
    let now = SystemTime::now();
    for entry in fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))? {
        let path = entry?.path();
        if path.is_dir() {
            touch(&path)?;
        } else {
            File::options()
                .write(true)
                .open(&path)
                .and_then(|file| file.set_modified(now))
                .with_context(|| format!("cannot touch {}", path.display()))?;
        }
    }
    Ok(())
}

// PyO3 reads the interpreter's configuration from this file instead of
// running an interpreter. The host's build script links a static CPython
// itself; PyO3 links a shared one. A free-threaded build sets
// `Py_GIL_DISABLED`, which changes the ABI PyO3 compiles for.
fn pyo3_config(metadata: &Value) -> Result<String> {
    let version = metadata["python_major_minor_version"]
        .as_str()
        .context("PYTHON.json names no version")?;
    let (shared, library) = if let Some(library) = static_lib(metadata)? {
        (false, library)
    } else {
        let library = metadata["build_info"]["core"]["shared_lib"]
            .as_str()
            .context("PYTHON.json names no libpython")?;
        (true, PathBuf::from(library))
    };
    let stem = library
        .file_stem()
        .and_then(OsStr::to_str)
        .context("libpython has no name")?;
    let name = stem.strip_prefix("lib").unwrap_or(stem);
    let flags = if metadata["python_config_vars"]["Py_GIL_DISABLED"] == "1" {
        "Py_GIL_DISABLED"
    } else {
        ""
    };
    Ok(format!(
        "implementation=CPython\nversion={version}\nshared={shared}\nabi3=false\n\
         lib_name={name}\npointer_width=64\nbuild_flags={flags}\n\
         suppress_build_script_link_lines={}\n",
        !shared
    ))
}

// CPython's objects are LLVM bitcode, which only an LLVM as new as the one
// that wrote them can read. Rust links them with its own lld. A shared
// CPython links no objects.
fn llvm(python: &Path, metadata: &Value) -> Result<()> {
    let Some(library) = static_lib(metadata)? else {
        return Ok(());
    };
    let library = python.join(library);
    let bytes = fs::read(&library).with_context(|| format!("cannot read {}", library.display()))?;
    let marker = b"clang version ";
    let Some(start) = bytes
        .windows(marker.len())
        .position(|window| window == marker)
    else {
        return Ok(());
    };
    let built = major(&bytes[start + marker.len()..]);
    let rust = rustc_version::version_meta()
        .ok()
        .and_then(|meta| meta.llvm_version)
        .map(|version| version.major);
    match (built, rust) {
        (Some(built), Some(rust)) if rust < built => bail!(
            "the embedded interpreter's CPython was compiled with LLVM {built}, but this Rust \
             uses LLVM {rust}, which cannot link it; update Rust with `rustup update`"
        ),
        _ => Ok(()),
    }
}

// The static libpython, if the build has one. PYTHON.json's `build_info`
// names the default build's library even in a free-threaded build, so take
// the configuration directory and library name that sysconfig reports, as
// the host's build script does.
fn static_lib(metadata: &Value) -> Result<Option<PathBuf>> {
    if !metadata["build_info"]["core"]["static_lib"].is_string() {
        return Ok(None);
    }
    let config = metadata["python_stdlib_platform_config"]
        .as_str()
        .context("PYTHON.json names no configuration directory")?;
    let library = metadata["python_config_vars"]["LIBRARY"]
        .as_str()
        .context("PYTHON.json names no static libpython")?;
    Ok(Some(Path::new(config).join(library)))
}

fn major(version: &[u8]) -> Option<u64> {
    let digits = version
        .iter()
        .take_while(|byte| byte.is_ascii_digit())
        .count();
    str::from_utf8(&version[..digits]).ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, File},
        path::Path,
        time::{Duration, SystemTime},
    };

    fn modified(path: &Path) -> SystemTime {
        fs::metadata(path).unwrap().modified().unwrap()
    }

    fn age(path: &Path, time: SystemTime) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(time)
            .unwrap();
    }

    // A copy that the target directory built before another one, or whose
    // executable something else rebuilt, comes out newer than the last build,
    // so Cargo rebuilds it. A copy built last stays as it is, so Cargo reuses
    // its build.
    #[test]
    fn refresh_dates_a_copy_after_the_last_build() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        fs::create_dir_all(&target).unwrap();
        let copies = ["a", "b"].map(|name| {
            let copy = dir.path().join(name);
            fs::create_dir_all(copy.join("src")).unwrap();
            fs::write(copy.join("src/main.rs"), name).unwrap();
            copy
        });
        let [a, b] = &copies;
        let source = a.join("src/main.rs");
        let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1);
        let executable = target.join("host");
        let build = |copy: &Path, contents: &str| {
            super::refresh(copy, &target).unwrap();
            fs::write(&executable, contents).unwrap();
            super::record(copy, &target, &executable).unwrap();
        };

        build(a, "a");
        age(&source, long_ago);
        super::refresh(a, &target).unwrap();
        assert_eq!(modified(&source), long_ago);

        build(b, "b");
        super::refresh(a, &target).unwrap();
        assert!(modified(&source) >= modified(&executable));

        build(a, "a");
        age(&source, long_ago);
        fs::write(&executable, "older").unwrap();
        super::refresh(a, &target).unwrap();
        assert!(modified(&source) >= modified(&executable));
    }
}
