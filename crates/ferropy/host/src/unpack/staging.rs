use std::{error::Error, path::Path};
#[cfg(unix)]
use std::{fs::Permissions, os::unix::fs::PermissionsExt as _};

use fs_mistrust::Mistrust;
use tempfile::{Builder, TempDir};

pub(super) fn create(parent: &Path, policy: &Mistrust) -> Result<TempDir, Box<dyn Error>> {
    #[cfg(unix)]
    let directory = {
        Builder::new()
            .permissions(Permissions::from_mode(0o700))
            .tempdir_in(parent)?
    };
    #[cfg(not(unix))]
    let directory = Builder::new().tempdir_in(parent)?;
    policy.verifier().secure_dir(directory.path())?;
    Ok(directory)
}

#[cfg(all(test, unix))]
#[path = "staging/tests.rs"]
mod tests;
