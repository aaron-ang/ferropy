//! Build a program the strict gate rejects into one binary that runs it in
//! an embedded `CPython` interpreter.
//!
//! The host, a small Rust binary that links `CPython`, is built once per
//! `CPython` build and cached, as is the compressed standard library. Each
//! program then copies the host with separate zip archives for its modules
//! and the standard library, which the binary unpacks into a cache on
//! its first run, so the program compiles no Rust. A program with functions
//! that run natively instead builds its own crate, which links the host
//! library and `CPython` and builds in the host's target directory, so it
//! reuses the host's compiled dependencies. For static builds the host's
//! build script prelinks the interpreter and extensions, so each new program
//! links machine code without optimizing the same LLVM bitcode again.
//! Its archive goes in a section too. The distribution's interpreter runs to
//! compile the code that the binary compares each new function's code with.
//! Where `CPython` cannot link statically, libpython and the C runtime go
//! beside the binary, and extension modules go in the archive.

mod bundle;
mod distribution;
mod libraries;
pub(super) mod references;
mod section;
mod tk;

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
use ruff_db::system::{SystemPath, SystemPathBuf};
use serde_json::Value;

use self::distribution::Python;
use super::resources::Resources;
use super::{Profile, cargo, embedded, package};
use crate::{
    codegen::Sources,
    cpython::{Module, Reference},
    python_version::Release,
    third_party::{StandardLibrary, Target},
};

/// The crate of a mixed program's native code, which links the host
/// library.
pub(super) struct Native<'a> {
    /// The crate's directory.
    pub(super) dir: &'a Path,
    /// The program's name.
    pub(super) name: &'a str,
    /// The crate's `main.rs`.
    pub(super) code: &'a str,
    /// The modules that define native functions.
    pub(super) modules: &'a [Module],
    /// The definitions whose code the crate reads from `src/references`,
    /// and where their bodies' operations are in it from `src/sites`.
    pub(super) references: &'a [Reference],
}

/// Write the program `sources` describes to `output`, as a copy of the host
/// for its release, or the build of `native` with the host linked in, with
/// its archive in a section.
///
/// Returns the libraries the binary loads from its directory, relative to
/// it, which this places there first.
pub(super) fn build(
    sources: &Sources,
    target: &Path,
    output: &Path,
    native: Option<&Native>,
    resources: &Resources,
) -> Result<Vec<PathBuf>> {
    let python = distribution::fetch(sources.python)?;
    let metadata = metadata(&python)?;
    let native = native
        .map(|native| {
            let references = references::compile(
                &executable(&python, &metadata)?,
                sources.python,
                native.modules,
                native.references,
            )?;
            Ok::<_, anyhow::Error>((native, references))
        })
        .transpose()?;
    let host = host(&python, &metadata, target, native.as_ref())?;
    let libraries = libraries::list(&python.dir, &metadata, &sources.files)?;
    libraries::place(&libraries, output.parent().unwrap_or(Path::new("")))?;
    let archive = bundle::archive(sources, resources)?;
    let stdlib = bundle::stdlib(&python, &metadata, sources)?;
    super::replace::file(output, |temporary| {
        section::write(&host, &stdlib, &archive, temporary).map_err(io::Error::other)?;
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

fn executable(python: &Python, metadata: &Value) -> Result<PathBuf> {
    Ok(python.dir.join(
        metadata["python_exe"]
            .as_str()
            .context("PYTHON.json names no interpreter")?,
    ))
}

fn metadata(python: &Python) -> Result<Value> {
    serde_json::from_str(&fs::read_to_string(python.dir.join("PYTHON.json"))?)
        .context("cannot read PYTHON.json")
}

/// The standard library shipped with `release`, including the extension
/// modules built into the interpreter or loaded from separate files.
///
/// # Errors
///
/// Returns an error if the build cannot be downloaded, its metadata cannot be
/// read or names no standard library directory or extension modules, or the
/// directory is not valid UTF-8.
pub(super) fn stdlib(release: Release) -> Result<StandardLibrary> {
    let python = distribution::fetch(release)?;
    let metadata = metadata(&python)?;
    let path = metadata["python_paths"]["stdlib"]
        .as_str()
        .context("PYTHON.json names no `stdlib` directory")?;
    let root = SystemPathBuf::from_path_buf(python.dir.join(path))
        .map_err(|path| anyhow::anyhow!("{} is not valid UTF-8", path.display()))?;
    let extensions = metadata["build_info"]["extensions"]
        .as_object()
        .context("PYTHON.json lists no extension modules")?
        .keys()
        .cloned()
        .collect();
    Ok(StandardLibrary { root, extensions })
}

/// Decode source with the bundled interpreter without executing the module.
///
/// # Errors
///
/// Returns an error if the interpreter cannot be fetched or run.
pub(super) fn decode(release: Release, path: &SystemPath) -> Result<Option<String>> {
    const SCRIPT: &str = "\
import json, sys, tokenize
try:
    with tokenize.open(sys.argv[1]) as source:
        text = source.read()
except (SyntaxError, UnicodeError, LookupError):
    text = None
print(json.dumps(text))
";
    let python = distribution::fetch(release)?;
    let executable = executable(&python, &metadata(&python)?)?;
    let output = Command::new(&executable)
        .args(["-I", "-S", "-c", SCRIPT])
        .arg(path.as_std_path())
        .output()
        .with_context(|| format!("cannot decode {path}"))?;
    if !output.status.success() {
        bail!(
            "cannot decode {path}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    serde_json::from_slice(&output.stdout).with_context(|| format!("cannot read decoded {path}"))
}

/// Report whether the interpreter of `release` compiles each module's source.
///
/// # Errors
///
/// Returns an error if the interpreter cannot be fetched or run.
pub(super) fn compilable(release: Release, modules: &[Module]) -> Result<Vec<bool>> {
    let python = distribution::fetch(release)?;
    references::compilable(&executable(&python, &metadata(&python)?)?, modules)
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
    let metadata = metadata(&python)?;
    let executable = executable(&python, &metadata)?;
    let output = Command::new(&executable)
        .args([
            "-I",
            "-S",
            "-c",
            "import importlib.machinery, json, sys, sysconfig\n\
             finders = importlib.machinery.BuiltinImporter, importlib.machinery.FrozenImporter\n\
             print(json.dumps([importlib.machinery.EXTENSION_SUFFIXES,\n\
             [name for name in sys.stdlib_module_names\n\
              if any(finder.find_spec(name) for finder in finders)],\n\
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
    let (suffixes, internal, free_threaded) = serde_json::from_slice(&output.stdout)
        .with_context(|| format!("cannot read what {} reports", executable.display()))?;
    Target::new(
        release.version,
        &executable,
        &libraries::beside(&python.dir, &metadata)?,
        suffixes,
        internal,
        free_threaded,
    )
}

// Cache hosts per interpreter build and share their dependencies with mixed
// programs. Hold the lock until the executable has been read.
fn host(
    python: &Python,
    metadata: &Value,
    target: &Path,
    native: Option<&(&Native, references::Compiled)>,
) -> Result<Vec<u8>> {
    llvm(python, metadata)?;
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
        // Both builds run the same script with different OUT_DIRs. This
        // directory belongs to one distribution and stays locked across both.
        ("FERROPY_PRELINK_DIR", host_target.as_os_str()),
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
    let host = match native {
        None => host,
        Some((native, references)) => {
            let cpython = embedded::CPYTHON.install(&parent)?;
            package::write_mixed(
                native.dir,
                native.name,
                native.code,
                &references.codes,
                &references.sites,
                &crate_dir,
                &cpython,
            )?;
            cargo::build(native.dir, &host_target, Profile::Release, &variables)?
                .context("Cargo did not report the program's executable")?
        }
    };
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
    let (len, modified) = identity(executable)?;
    Some(format!(
        "{}\n{}\n{modified}\n{len}\n",
        crate_dir.display(),
        executable.display(),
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
fn llvm(python: &Python, metadata: &Value) -> Result<()> {
    let Some(library) = static_lib(metadata)? else {
        return Ok(());
    };
    let Some(built) = built_llvm(python, &library)? else {
        return Ok(());
    };
    let rust = rustc_version::version_meta()
        .ok()
        .and_then(|meta| meta.llvm_version)
        .map(|version| version.major);
    match rust {
        Some(rust) if rust < built => bail!(
            "the embedded interpreter's CPython was compiled with LLVM {built}, but this Rust \
             uses LLVM {rust}, which cannot link it; update Rust with `rustup update`"
        ),
        _ => Ok(()),
    }
}

// Reading libpython dominates warm checks. Cache its LLVM version until
// its size or modification time changes.
fn built_llvm(python: &Python, library: &Path) -> Result<Option<u64>> {
    let library = python.dir.join(library);
    let identity = || identity(&library);
    python.cached(
        "libpython-llvm",
        "json",
        include_str!("fallback.rs"),
        |bytes| {
            let (len, modified, built) = serde_json::from_slice(&bytes).ok()?;
            (identity() == Some((len, modified))).then_some(built)
        },
        || {
            let (len, modified) =
                identity().with_context(|| format!("cannot read {}", library.display()))?;
            let bytes =
                fs::read(&library).with_context(|| format!("cannot read {}", library.display()))?;
            let marker = b"clang version ";
            let built: Option<u64> = bytes
                .windows(marker.len())
                .position(|window| window == marker)
                .and_then(|start| major(&bytes[start + marker.len()..]));
            Ok(serde_json::to_vec(&(len, modified, built))?)
        },
    )
}

// The size and modification time of the file at `path`, in signed
// nanoseconds from the Unix epoch so that an earlier time still counts.
fn identity(path: &Path) -> Option<(u64, i128)> {
    let metadata = fs::metadata(path).ok()?;
    let modified = metadata.modified().ok()?;
    let nanos = match modified.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => i128::try_from(after.as_nanos()).ok()?,
        Err(before) => -i128::try_from(before.duration().as_nanos()).ok()?,
    };
    Some((metadata.len(), nanos))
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
mod tests;
