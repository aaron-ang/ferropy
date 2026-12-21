//! Find the distribution whose `RECORD` lists a file, and the files it
//! installs.

use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context as _, Result};
use csv::ReaderBuilder;

use super::disk;

/// The distributions in some `site-packages` directories.
pub(super) struct Index {
    distributions: Vec<Distribution>,
    owners: HashMap<PathBuf, usize>,
}

struct Distribution {
    root: PathBuf,
    info: String,
    entries: Vec<String>,
}

impl Index {
    pub(super) fn read(roots: &[PathBuf]) -> Result<Self> {
        let mut index = Self {
            distributions: Vec::new(),
            owners: HashMap::new(),
        };
        for root in roots {
            for name in disk::names(root)? {
                let info = root.join(&name);
                if !name.ends_with(".dist-info") || !disk::is_dir(&info)? {
                    continue;
                }
                let Some(record) = disk::text(&info.join("RECORD"))? else {
                    continue;
                };
                let entries = entries(&record)
                    .with_context(|| format!("cannot read {}", info.join("RECORD").display()))?;
                let number = index.distributions.len();
                for entry in &entries {
                    index.owners.entry(root.join(entry)).or_insert(number);
                }
                index.distributions.push(Distribution {
                    root: root.clone(),
                    info: name,
                    entries,
                });
            }
        }
        Ok(index)
    }

    pub(super) fn root(&self, number: usize) -> &Path {
        &self.distributions[number].root
    }

    pub(super) fn owner(&self, path: &Path) -> Option<usize> {
        self.owners.get(path).copied()
    }

    /// The files of distribution `number` that the interpreter can use, by
    /// archive name, with copies of its license files under
    /// `ferropy-licenses/<project>/`. Bytecode stays out, as the interpreter
    /// compiles the source again. Extension modules and the shared libraries
    /// they or `ctypes` load stay in, in the layout that their search paths
    /// expect.
    pub(super) fn files(&self, number: usize) -> Result<Vec<(PathBuf, String)>> {
        let distribution = &self.distributions[number];
        let info = distribution.info.as_str();
        let project = info.split('-').next().unwrap_or_default();
        let mut files = Vec::new();
        for entry in &distribution.entries {
            if is_bytecode(entry) || !disk::is_plain(&distribution.root, Path::new(entry))? {
                continue;
            }
            let path = distribution.root.join(entry);
            // PEP 639 puts license files in `licenses/`; older wheels put
            // them at the top of `.dist-info`.
            let license = entry
                .strip_prefix(info)
                .and_then(|rest| rest.strip_prefix('/'))
                .and_then(|rest| {
                    rest.strip_prefix("licenses/").or_else(|| {
                        let upper = rest.to_uppercase();
                        let named = ["LICENSE", "LICENCE", "COPYING", "NOTICE"]
                            .iter()
                            .any(|prefix| upper.starts_with(prefix));
                        (named && !rest.contains('/')).then_some(rest)
                    })
                });
            if let Some(license) = license {
                files.push((
                    path.clone(),
                    format!("ferropy-licenses/{project}/{license}"),
                ));
            }
            files.push((path, entry.clone()));
        }
        Ok(files)
    }
}

fn entries(record: &str) -> csv::Result<Vec<String>> {
    let mut reader = ReaderBuilder::new()
        .has_headers(false)
        .from_reader(record.as_bytes());
    let mut entries = Vec::new();
    for row in reader.deserialize() {
        let (path, _, _): (String, String, String) = row?;
        if is_inside(&path) {
            entries.push(path);
        }
    }
    Ok(entries)
}

// Report whether a recorded path names compiled Python, which the
// interpreter writes again where it needs it.
fn is_bytecode(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|extension| extension == "pyc")
        || path.contains("__pycache__/")
}

// Report whether a recorded path names a file inside the distribution's
// directory, unlike its scripts and data files.
fn is_inside(path: &str) -> bool {
    !path.is_empty()
        && !path.contains('\\')
        && Path::new(path)
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
}

#[cfg(test)]
mod tests;
