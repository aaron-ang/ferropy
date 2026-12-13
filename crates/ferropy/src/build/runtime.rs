//! The runtime crate, embedded in ferropy and written out for the programs it
//! builds, so each program links the runtime this compiler emits code for.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process,
};

use anyhow::{Context, Result};

use super::package;

// Each runtime source file by its path in `src`, as the build script finds it.
const SOURCES: &[(&str, &str)] = include!(concat!(env!("OUT_DIR"), "/runtime_sources.rs"));

const MANIFEST: &str = include_str!("../../runtime/Cargo.toml.in");

/// Write the runtime crate into `parent` unless it is there already, and
/// return its directory.
///
/// The directory is named after ferropy's version and a hash of the sources,
/// so a ferropy built from changed sources writes a fresh copy. Each copy is
/// written to a temporary directory and renamed into place, so concurrent
/// builds never see a partial one.
pub(super) fn install(parent: &Path) -> Result<PathBuf> {
    let name = format!("runtime-{}-{:016x}", env!("CARGO_PKG_VERSION"), hash());
    let dir = parent.join(&name);
    if complete(&dir) {
        return Ok(dir);
    }
    // Tools that prune target directories, such as CI caches, can leave a copy
    // with files missing, so an incomplete copy is replaced.
    fs::remove_dir_all(&dir).ok();
    let temporary = parent.join(format!(".{name}.{}.tmp", process::id()));
    let written = write(&temporary).and_then(|()| fs::rename(&temporary, &dir));
    if written.is_err() {
        fs::remove_dir_all(&temporary).ok();
    }
    // Another build may have renamed its copy into place first.
    if complete(&dir) {
        return Ok(dir);
    }
    written.with_context(|| format!("cannot write the runtime to {}", dir.display()))?;
    Ok(dir)
}

fn complete(dir: &Path) -> bool {
    dir.join("Cargo.toml").is_file()
        && SOURCES
            .iter()
            .all(|(path, _)| dir.join("src").join(path).is_file())
}

fn write(dir: &Path) -> io::Result<()> {
    fs::remove_dir_all(dir).ok();
    fs::create_dir_all(dir)?;
    fs::write(dir.join("Cargo.toml"), MANIFEST)?;
    for (path, contents) in SOURCES {
        let path = dir.join("src").join(path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, contents)?;
    }
    Ok(())
}

// Source text has no NUL bytes, so they separate the files unambiguously.
fn hash() -> u64 {
    let mut bytes = MANIFEST.as_bytes().to_vec();
    for (path, contents) in SOURCES {
        for part in [path, contents] {
            bytes.push(0);
            bytes.extend_from_slice(part.as_bytes());
        }
    }
    package::fnv1a(&bytes)
}

#[cfg(test)]
mod tests {
    use super::SOURCES;

    #[test]
    fn sources_include_the_library_root() {
        assert!(SOURCES.iter().any(|(path, _)| *path == "lib.rs"));
    }
}
