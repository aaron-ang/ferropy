use std::{
    fs::{self, Metadata},
    path::{Path, PathBuf},
    str::FromStr,
};

use anyhow::{Context, Result, bail};
use walkdir::WalkDir;

use super::{Resources, paths};

/// A file or directory copied into a fallback program's directory tree.
///
/// Parse `SOURCE=DEST`, where `SOURCE` is relative to the working directory
/// and `DEST` is a directory relative to the entry module. A directory copies
/// its contents; a file keeps its basename. Parent destinations are allowed.
/// The last `=` separates the two, so only `SOURCE` may contain one.
#[derive(Clone, Debug)]
pub struct DataInclude {
    source: PathBuf,
    destination: String,
}

impl FromStr for DataInclude {
    type Err = anyhow::Error;

    fn from_str(value: &str) -> Result<Self> {
        let (source, destination) = value.rsplit_once('=').context(
            "expected SOURCE=DEST, with a destination directory relative to the entry module",
        )?;
        if source.is_empty() {
            bail!("the data source is empty");
        }
        let destination = paths::normalize(destination)?;
        Ok(Self {
            source: source.into(),
            destination,
        })
    }
}

pub(super) fn check(include: &DataInclude) -> Result<Metadata> {
    let source = &include.source;
    let metadata = fs::symlink_metadata(source)
        .with_context(|| format!("cannot read data source {}", source.display()))?;
    if !metadata.is_file() && !metadata.is_dir() {
        bail!(
            "data source {} is not a regular file or directory",
            source.display()
        );
    }
    Ok(metadata)
}

pub(super) fn collect(include: &DataInclude, resources: &mut Resources) -> Result<()> {
    let directory = check(include)?.is_dir();
    for entry in WalkDir::new(&include.source).sort_by_file_name() {
        let entry = entry
            .with_context(|| format!("cannot read data source {}", include.source.display()))?;
        if !entry.file_type().is_file() && !entry.file_type().is_dir() {
            bail!(
                "data source {} is not a regular file or directory",
                entry.path().display()
            );
        }
        let relative = if directory {
            entry.path().strip_prefix(&include.source)?
        } else {
            Path::new(entry.file_name())
        };
        let relative = relative
            .components()
            .map(|part| {
                part.as_os_str()
                    .to_str()
                    .context("a data path is not valid UTF-8")
            })
            .collect::<Result<Vec<_>>>()?
            .join("/");
        let name = format!("{}/{relative}", include.destination);
        if entry.file_type().is_dir() {
            resources.directory(&name)?;
        } else {
            resources.add(&name, fs::read(entry.path())?)?;
        }
    }
    Ok(())
}
