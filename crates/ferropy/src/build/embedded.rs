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
    pub(super) manifest: &'static str,
    files: &'static [(&'static str, &'static str)],
    /// Embedded crates the manifest names by path: the string
    /// `"@<name>@"` stands for each one's installed copy.
    dependencies: &'static [&'static Embedded],
}

/// The runtime that generated code calls.
pub(super) const RUNTIME: Embedded = Embedded {
    name: "runtime",
    manifest: include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/runtime/Cargo.toml.in"
    )),
    files: include!(concat!(env!("OUT_DIR"), "/runtime_sources.rs")),
    dependencies: &[],
};

/// The crate that the native code of mixed programs calls.
pub(super) const CPYTHON: Embedded = Embedded {
    name: "cpython",
    manifest: include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/cpython/Cargo.toml.in"
    )),
    files: include!(concat!(env!("OUT_DIR"), "/cpython_sources.rs")),
    dependencies: &[&RUNTIME],
};

/// The host that runs programs in the embedded interpreter.
pub(super) const HOST: Embedded = Embedded {
    name: "host",
    manifest: include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/host/Cargo.toml.in")),
    files: include!(concat!(env!("OUT_DIR"), "/host_sources.rs")),
    dependencies: &[&CPYTHON],
};

impl Embedded {
    /// Write the crate into `parent` unless it is there already, with the
    /// crates it depends on.
    ///
    /// The directory name holds ferropy's version and a hash of the sources
    /// and of the manifest, which names the dependencies' copies, so changed
    /// sources get a fresh copy. Each copy is renamed into place from a
    /// temporary directory, so concurrent builds never see a partial one.
    pub(super) fn install(&self, parent: &Path) -> Result<PathBuf> {
        let mut manifest = self.manifest.to_owned();
        for dependency in self.dependencies {
            let dir = dependency.install(parent)?;
            let path = dir
                .to_str()
                .with_context(|| format!("{} is not valid UTF-8", dir.display()))?;
            let path = toml::Value::String(path.to_owned()).to_string();
            manifest = manifest.replace(&format!("\"@{}@\"", dependency.name), &path);
        }
        let name = format!(
            "{}-{}-{:016x}",
            self.name,
            env!("CARGO_PKG_VERSION"),
            self.hash(&manifest)
        );
        let dir = parent.join(name);
        if self.complete(&dir) {
            return Ok(dir);
        }
        self.install_missing(parent, &dir, &manifest)
            .with_context(|| {
                format!("cannot write the {} crate to {}", self.name, dir.display())
            })?;
        Ok(dir)
    }

    fn install_missing(&self, parent: &Path, dir: &Path, manifest: &str) -> io::Result<()> {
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
        self.write(temporary.path(), manifest)?;
        fs::rename(temporary.path(), dir)?;
        let _ = temporary.keep();
        Ok(())
    }

    fn complete(&self, dir: &Path) -> bool {
        dir.join("Cargo.toml").is_file()
            && self.files.iter().all(|(path, _)| dir.join(path).is_file())
    }

    fn write(&self, dir: &Path, manifest: &str) -> io::Result<()> {
        fs::write(dir.join("Cargo.toml"), manifest)?;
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
    fn hash(&self, manifest: &str) -> u64 {
        let mut bytes = manifest.as_bytes().to_vec();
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
