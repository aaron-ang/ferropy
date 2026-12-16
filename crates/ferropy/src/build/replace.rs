//! Replace files that a running program may hold open.

use std::{fs, io, path::Path, process};

use anyhow::{Result, anyhow};

/// Write `output` as a temporary file beside it, then rename it into place.
/// Overwriting the old file in place would fail while it runs and, on macOS,
/// would make the kernel kill the new binary for a stale code signature.
pub(super) fn file(output: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> Result<()> {
    let name = output.file_name().unwrap_or_default().to_string_lossy();
    let temporary = output.with_file_name(format!(".{name}.{}.tmp", process::id()));
    write(&temporary)
        .map_err(anyhow::Error::from)
        .and_then(|()| fs::rename(&temporary, output).map_err(replacing))
        .inspect_err(|_| {
            fs::remove_file(&temporary).ok();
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
