//! Build a program the strict gate rejects into one binary that runs it in
//! an embedded `CPython` interpreter.
//!
//! The host, a small Rust binary that links `CPython`, is built once per
//! `CPython` build and cached. Each program then copies the host and appends
//! a zip archive of its modules and the standard library, so no program
//! compiles any Rust. Where `CPython` cannot link statically, its shared
//! libraries go beside the binary.

mod bundle;
mod distribution;
mod libraries;

pub(super) use self::{bundle::MISSING, libraries::copy_all};

use std::{
    env,
    ffi::OsStr,
    fs::{self, File},
    path::{Path, PathBuf},
    process::{self, Command},
    str,
    time::SystemTime,
};

use anyhow::{Context, Result, bail};
use serde_json::Value;

use self::distribution::Python;
use super::{Profile, cargo, embedded, package};
use crate::codegen::Sources;

/// Write the program `sources` describes to `output`, as a copy of the host
/// for its release with its archive appended.
///
/// Returns the libraries the binary loads from its directory, relative to
/// it, which this places there first.
pub(super) fn build(sources: &Sources, target: &Path, output: &Path) -> Result<Vec<PathBuf>> {
    let python = distribution::fetch(sources.python)?;
    let metadata: Value =
        serde_json::from_str(&fs::read_to_string(python.dir.join("PYTHON.json"))?)
            .context("cannot read PYTHON.json")?;
    let mut binary = host(&python, &metadata, target)?;
    let libraries = libraries::list(&python.dir, &metadata)?;
    libraries::place(&libraries, output.parent().unwrap_or(Path::new("")))?;
    binary.extend_from_slice(&bundle::archive(sources, &python.dir)?);
    // Replace the output rather than rewrite it, since a running copy keeps
    // the old file open for execution.
    let temporary = output.with_extension(format!("{}.tmp", process::id()));
    let written = fs::write(&temporary, binary)
        .map_err(anyhow::Error::from)
        .and_then(|()| executable(&temporary))
        .and_then(|()| fs::rename(&temporary, output).map_err(super::replacing));
    if written.is_err() {
        fs::remove_file(&temporary).ok();
    }
    written.with_context(|| format!("cannot write {}", output.display()))?;
    Ok(libraries.into_iter().map(|library| library.path).collect())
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
    let config = python.dir.join("pyo3-config.txt");
    // Cargo reruns PyO3's build scripts, and relinks CPython, whenever the
    // file changes.
    package::write_if_changed(&config, &pyo3_config(metadata)?)?;
    let host_target = hosts.join(&python.name);
    let lock = hosts.join(format!("{}.lock", python.name));
    let lock = File::create(&lock)
        .and_then(|file| file.lock().map(|()| file))
        .with_context(|| format!("cannot lock {}", lock.display()))?;
    refresh(&crate_dir, &host_target)?;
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
    let binary = fs::read(&host).with_context(|| format!("cannot read {}", host.display()))?;
    drop(lock);
    Ok(binary)
}

// Cargo rebuilds when sources are newer than its last build, so a host copy
// installed before another copy was built looks up to date. Touch a copy's
// sources whenever the target directory last built another one.
fn refresh(crate_dir: &Path, target: &Path) -> Result<()> {
    let built = target.join("ferropy-host-sources");
    let name = crate_dir.to_string_lossy();
    if fs::read_to_string(&built).is_ok_and(|last| last == name) {
        return Ok(());
    }
    touch(crate_dir)?;
    fs::create_dir_all(target).with_context(|| format!("cannot create {}", target.display()))?;
    fs::write(&built, name.as_bytes()).with_context(|| format!("cannot write {}", built.display()))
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
// itself; PyO3 links a shared one.
fn pyo3_config(metadata: &Value) -> Result<String> {
    let version = metadata["python_major_minor_version"]
        .as_str()
        .context("PYTHON.json names no version")?;
    let core = &metadata["build_info"]["core"];
    let (shared, name) = if core["static_lib"].is_string() {
        (false, format!("python{version}"))
    } else {
        let library = core["shared_lib"]
            .as_str()
            .context("PYTHON.json names no libpython")?;
        let name = Path::new(library)
            .file_stem()
            .and_then(OsStr::to_str)
            .context("libpython has no name")?;
        (true, name.to_owned())
    };
    Ok(format!(
        "implementation=CPython\nversion={version}\nshared={shared}\nabi3=false\n\
         lib_name={name}\npointer_width=64\nbuild_flags=\n\
         suppress_build_script_link_lines={}\n",
        !shared
    ))
}

// CPython's objects are LLVM bitcode, which only an LLVM as new as the one
// that wrote them can read. Rust links them with its own lld. A shared
// CPython links no objects.
fn llvm(python: &Path, metadata: &Value) -> Result<()> {
    let Some(library) = metadata["build_info"]["core"]["static_lib"].as_str() else {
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
#[expect(clippy::unnecessary_wraps, reason = "Unix can fail to mark it")]
fn executable(_: &Path) -> Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        fs::{self, File},
        path::Path,
        time::{Duration, SystemTime},
    };

    use super::refresh;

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

    // A copy that the target directory built before another one comes out
    // newer than the last build, so Cargo rebuilds it. A copy built last
    // stays as it is, so Cargo reuses its build.
    #[test]
    fn refresh_dates_a_copy_after_the_last_build() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        let copies = ["a", "b"].map(|name| {
            let copy = dir.path().join(name);
            fs::create_dir_all(copy.join("src")).unwrap();
            fs::write(copy.join("src/main.rs"), name).unwrap();
            copy
        });
        let [a, b] = &copies;
        let source = a.join("src/main.rs");
        let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1);
        let build = target.join("build");

        refresh(a, &target).unwrap();
        fs::write(&build, "a").unwrap();
        age(&source, long_ago);
        refresh(a, &target).unwrap();
        assert_eq!(modified(&source), long_ago);

        refresh(b, &target).unwrap();
        fs::write(&build, "b").unwrap();
        refresh(a, &target).unwrap();
        assert!(modified(&source) >= modified(&build));
    }
}
