//! Replace files that a running program may hold open.

use std::{
    fs::{self, File},
    io,
    path::Path,
};

use anyhow::{Result, anyhow};
use tempfile::Builder;

/// Write `output` as a temporary file beside it, then rename it into place.
/// Overwriting the old file in place would fail while it runs and, on macOS,
/// would make the kernel kill the new binary for a stale code signature.
/// The file gets the permissions of any new file, which the umask limits.
pub(super) fn file(output: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> Result<()> {
    let dir = output
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut builder = Builder::new();
    // Temporary files are private by default.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        builder.permissions(fs::Permissions::from_mode(0o666));
    }
    let mut temporary = builder.tempfile_in(dir)?;
    write(temporary.as_file_mut())?;
    temporary
        .persist(output)
        .map_err(|error| replacing(error.error))?;
    Ok(())
}

/// Copy `source` to `output` with its permissions, as [`file`] writes.
pub(super) fn copy(source: &Path, output: &Path) -> Result<()> {
    file(output, |temporary| {
        io::copy(&mut File::open(source)?, temporary)?;
        temporary.set_permissions(fs::metadata(source)?.permissions())
    })
}

// Windows refuses to replace a file that a running program holds open.
fn replacing(error: io::Error) -> anyhow::Error {
    if cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied {
        anyhow!("{error}; close the program if it is running")
    } else {
        error.into()
    }
}
