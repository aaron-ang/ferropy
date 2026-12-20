use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Error, Result};

use self::directory::Directory;
use super::{cache, fallback};

mod directory;

/// A built artifact and ownership of any temporary executable files.
///
/// Keep this value alive while using [`Self::path`]. Dropping it removes a
/// temporary executable and its companion libraries. Explicit outputs and
/// library targets remain on disk.
///
/// Temporary executables live in `tmp/` in ferropy's cache directory. A
/// process killed before it drops its artifact leaves them behind, and the
/// next temporary artifact removes them.
#[derive(Debug)]
#[must_use]
pub struct Artifact {
    path: PathBuf,
    directory: Option<Directory>,
}

impl Artifact {
    /// The executable, shared library or Rust package produced by the build.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// A command that runs [`Self::path`].
    ///
    /// On Unix, every process this one starts from now on inherits the lock
    /// that keeps a temporary executable's directory. If this process is
    /// killed, the directory stays until those processes exit too, so a
    /// program that starts its own executable again keeps working.
    ///
    /// # Errors
    ///
    /// Returns an error if the lock cannot be shared.
    pub fn command(&self) -> Result<Command> {
        if let Some(directory) = &self.directory {
            directory
                .share_lock()
                .context("cannot share the temporary executable's lock")?;
        }
        Ok(Command::new(&self.path))
    }

    pub(super) fn persistent(path: PathBuf) -> Self {
        Self {
            path,
            directory: None,
        }
    }

    pub(super) fn temporary(executable: &Path, libraries: &[PathBuf]) -> Result<Self> {
        Self::temporary_in(&temporary_dir()?, executable, libraries)
    }

    fn temporary_in(dir: &Path, executable: &Path, libraries: &[PathBuf]) -> Result<Self> {
        let parent = executable
            .parent()
            .context("the executable has no parent directory")?;
        let name = executable
            .file_name()
            .context("the executable has no file name")?;
        let directory = Directory::create(dir, name)?;
        let path = directory.path().join(name);
        // A linker may rewrite its output in place, so this must not be a hard link.
        fs::copy(executable, &path)
            .with_context(|| format!("cannot copy executable {}", executable.display()))?;
        fallback::copy_all(libraries, parent, directory.path())?;
        Ok(Self {
            path,
            directory: Some(directory),
        })
    }
}

/// Remove the temporary executables that no live process owns, as creating
/// a temporary [`Artifact`] does, and return how many directories went.
///
/// # Errors
///
/// Returns an error if the cache directory cannot be resolved.
pub fn remove_abandoned_executables() -> Result<usize> {
    Ok(directory::sweep(&temporary_dir()?))
}

fn temporary_dir() -> Result<PathBuf> {
    Ok(cache::root().map_err(Error::msg)?.join("tmp"))
}

#[cfg(test)]
mod tests;
