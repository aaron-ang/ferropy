use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use tempfile::TempDir;

use super::fallback;

/// A built artifact and ownership of any temporary executable files.
///
/// Keep this value alive while using [`Self::path`]. Dropping it removes a
/// temporary executable and its companion libraries. Explicit outputs and
/// library targets remain on disk.
#[derive(Debug)]
#[must_use]
pub struct Artifact {
    path: PathBuf,
    _directory: Option<TempDir>,
}

impl Artifact {
    /// The executable, shared library or Rust package produced by the build.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn persistent(path: PathBuf) -> Self {
        Self {
            path,
            _directory: None,
        }
    }

    pub(super) fn temporary(executable: &Path, libraries: &[PathBuf]) -> Result<Self> {
        let parent = executable
            .parent()
            .context("the executable has no parent directory")?;
        let name = executable
            .file_name()
            .context("the executable has no file name")?;
        let directory = tempfile::Builder::new().prefix("ferropy-run-").tempdir()?;
        let path = directory.path().join(name);
        // A linker may rewrite its output in place, so this must not be a hard link.
        fs::copy(executable, &path)
            .with_context(|| format!("cannot copy executable {}", executable.display()))?;
        fallback::copy_all(libraries, parent, directory.path())?;
        Ok(Self {
            path,
            _directory: Some(directory),
        })
    }
}

#[cfg(test)]
mod tests;
