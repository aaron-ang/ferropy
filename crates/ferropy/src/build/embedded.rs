//! Crates embedded in ferropy and written out for the programs it builds, so
//! each program links the code this compiler emits for, including in a
//! development checkout.

use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use tempfile::TempDir;

use super::package;

/// A crate's manifest and its Rust files, by path relative to the crate.
pub(super) struct Embedded {
    name: &'static str,
    manifest: &'static str,
    files: &'static [(&'static str, &'static str)],
}

/// The runtime that generated code calls.
pub(super) const RUNTIME: Embedded = Embedded {
    name: "runtime",
    manifest: include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/runtime/Cargo.toml.in"
    )),
    files: include!(concat!(env!("OUT_DIR"), "/runtime_sources.rs")),
};

/// The host that runs programs in the embedded interpreter.
pub(super) const HOST: Embedded = Embedded {
    name: "host",
    manifest: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/host/Cargo.toml.in")),
    files: include!(concat!(env!("OUT_DIR"), "/host_sources.rs")),
};

impl Embedded {
    /// Write the crate into `parent` unless it is there already.
    ///
    /// The directory name holds ferropy's version and a hash of the sources,
    /// so changed sources get a fresh copy. Each copy is renamed into place
    /// from a temporary directory, so concurrent builds never see a partial one.
    pub(super) fn install(&self, parent: &Path) -> Result<PathBuf> {
        let name = format!(
            "{}-{}-{:016x}",
            self.name,
            env!("CARGO_PKG_VERSION"),
            self.hash()
        );
        let dir = parent.join(name);
        if self.complete(&dir) {
            return Ok(dir);
        }
        self.install_missing(parent, &dir).with_context(|| {
            format!("cannot write the {} crate to {}", self.name, dir.display())
        })?;
        Ok(dir)
    }

    fn install_missing(&self, parent: &Path, dir: &Path) -> io::Result<()> {
        // The copy may have appeared since the cache miss. Check again
        // under a lock outside the directory we might remove.
        let lock = File::create(dir.with_added_extension("lock"))?;
        lock.lock()?;
        if self.complete(dir) {
            return Ok(());
        }
        // Tools that prune target directories, such as CI caches, can leave
        // a copy with files missing, so an incomplete copy is replaced.
        if let Err(error) = fs::remove_dir_all(dir)
            && error.kind() != io::ErrorKind::NotFound
        {
            return Err(error);
        }
        let temporary = TempDir::new_in(parent)?;
        self.write(temporary.path())?;
        fs::rename(temporary.path(), dir)?;
        let _ = temporary.keep();
        Ok(())
    }

    fn complete(&self, dir: &Path) -> bool {
        dir.join("Cargo.toml").is_file()
            && self.files.iter().all(|(path, _)| dir.join(path).is_file())
    }

    fn write(&self, dir: &Path) -> io::Result<()> {
        fs::write(dir.join("Cargo.toml"), self.manifest)?;
        for (path, contents) in self.files {
            let path = dir.join(path);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(path, contents)?;
        }
        Ok(())
    }

    // Source text has no NUL bytes, so they separate the files unambiguously.
    fn hash(&self) -> u64 {
        let mut bytes = self.manifest.as_bytes().to_vec();
        for (path, contents) in self.files {
            for part in [path, contents] {
                bytes.push(0);
                bytes.extend_from_slice(part.as_bytes());
            }
        }
        package::fnv1a(&bytes)
    }
}

#[cfg(test)]
mod tests;
