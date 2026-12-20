use std::{
    fs::{self, File},
    io::Read as _,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use sha2::{Digest as _, Sha256};

use super::replace;

pub(super) fn binary(executable: &Path, libraries: &[PathBuf], target: &Path) -> Result<PathBuf> {
    let parent = executable
        .parent()
        .context("the executable has no parent directory")?;
    let name = executable
        .file_name()
        .context("the executable has no file name")?;
    let mut sources = vec![executable.to_owned()];
    sources.extend(libraries.iter().map(|name| parent.join(name)));
    sources.sort();
    let mut hash = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    for path in &sources {
        let name = path
            .file_name()
            .context("a binary dependency has no file name")?
            .as_encoded_bytes();
        hash.update(name.len().to_le_bytes());
        hash.update(name);
        let mut source = File::open(path)
            .with_context(|| format!("cannot read binary dependency {}", path.display()))?;
        hash.update(source.metadata()?.len().to_le_bytes());
        loop {
            let read = source.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hash.update(&buffer[..read]);
        }
    }
    let directory = target.join("ferropy").join("binaries");
    fs::create_dir_all(&directory)
        .with_context(|| format!("cannot create {}", directory.display()))?;
    let output = directory.join(hex::encode(hash.finalize()));
    if !output.is_dir() {
        let staging = tempfile::tempdir_in(&directory)?;
        for source in sources {
            let name = source
                .file_name()
                .context("a binary dependency has no file name")?;
            // Linkers may rewrite their output in place; a hard link would share those writes.
            replace::copy(&source, &staging.path().join(name))?;
        }
        match fs::rename(staging.path(), &output) {
            Ok(()) => {}
            Err(_) if output.is_dir() => {}
            Err(error) => return Err(error).context("cannot publish the built program"),
        }
    }
    Ok(output.join(name))
}

#[cfg(test)]
mod tests;
