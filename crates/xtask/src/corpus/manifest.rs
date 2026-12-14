//! The corpus manifest, `crates/ferropy/tests/corpus/corpus.toml`, and the
//! accepted programs vendored beside it for the differential test.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result};
use serde::Deserialize;

/// Where the corpus comes from and which accepted programs tests skip.
#[derive(Deserialize)]
pub(super) struct Manifest {
    pub(super) repository: String,
    /// The reason the differential test skips each accepted program.
    #[serde(default)]
    pub(super) skip: BTreeMap<String, String>,
    #[serde(skip)]
    dir: PathBuf,
}

impl Manifest {
    /// Read the manifest of the workspace at `workspace`.
    ///
    /// # Errors
    ///
    /// Returns an error if the manifest cannot be read or parsed.
    pub(super) fn load(workspace: &Path) -> Result<Self> {
        let dir = workspace.join("crates/ferropy/tests/corpus");
        let path = dir.join("corpus.toml");
        let text =
            fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let mut manifest: Self =
            toml::from_str(&text).with_context(|| format!("cannot parse {}", path.display()))?;
        manifest.dir = dir;
        Ok(manifest)
    }

    fn programs(&self) -> PathBuf {
        self.dir.join("programs")
    }

    /// The vendored programs by path, with `/` separators, sorted.
    ///
    /// # Errors
    ///
    /// Returns an error if the vendored directory cannot be read.
    pub(super) fn vendored(&self) -> Result<Vec<String>> {
        let root = self.programs();
        if !root.exists() {
            return Ok(Vec::new());
        }
        super::programs(&root)
    }

    /// The programs to vendor among `accepted`, the programs accepted for
    /// every supported release with the siblings each imports: those tests
    /// do not skip whose siblings are vendored too. Prints why each other
    /// program is left out.
    pub(super) fn vendorable<'a>(
        &self,
        accepted: impl IntoIterator<Item = (&'a str, &'a [String])>,
    ) -> BTreeSet<String> {
        let mut kept: BTreeMap<&str, &[String]> = accepted
            .into_iter()
            .filter(|(path, _)| !self.skip.contains_key(*path))
            .collect();
        // Leaving a program out can leave out the programs that import it.
        loop {
            let dropped: Vec<(&str, &str)> = kept
                .iter()
                .filter_map(|(&path, &siblings)| {
                    let missing = siblings
                        .iter()
                        .find(|sibling| !kept.contains_key(sibling.as_str()))?;
                    Some((path, missing.as_str()))
                })
                .collect();
            if dropped.is_empty() {
                break;
            }
            for (path, sibling) in dropped {
                eprintln!("Not vendoring {path}: it imports {sibling}, which is not vendored");
                kept.remove(path);
            }
        }
        kept.into_keys().map(str::to_owned).collect()
    }

    /// Replace the vendored programs with the `programs` from `checkout`, and
    /// the package markers of their directories.
    ///
    /// # Errors
    ///
    /// Returns an error if a file cannot be removed or copied.
    pub(super) fn vendor(&self, checkout: &Path, programs: &BTreeSet<String>) -> Result<()> {
        let root = self.programs();
        if root.exists() {
            fs::remove_dir_all(&root)
                .with_context(|| format!("cannot remove {}", root.display()))?;
        }
        let mut packages = BTreeSet::new();
        for path in programs {
            let target = root.join(path);
            fs::create_dir_all(target.parent().context("a program has a parent")?)?;
            fs::copy(checkout.join(path), &target)
                .with_context(|| format!("cannot vendor {path}"))?;
            packages.extend(Path::new(path).ancestors().skip(1).map(Path::to_owned));
        }
        // A program imports a package beside it through its marker.
        for package in packages {
            let marker = package.join("__init__.py");
            if checkout.join(&marker).is_file() {
                fs::copy(checkout.join(&marker), root.join(&marker))
                    .with_context(|| format!("cannot vendor {}", marker.display()))?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vendors_programs_with_their_siblings() {
        let manifest = Manifest {
            repository: String::new(),
            skip: BTreeMap::from([("skipped.py".to_owned(), "reads input".to_owned())]),
            dir: PathBuf::new(),
        };
        let siblings = |paths: &[&str]| paths.iter().map(|&path| path.to_owned()).collect();
        let accepted: Vec<(&str, Vec<String>)> = vec![
            ("alone.py", siblings(&[])),
            ("skipped.py", siblings(&[])),
            ("imports_skipped.py", siblings(&["skipped.py"])),
            ("imports_dropped.py", siblings(&["imports_skipped.py"])),
            ("imports_rejected.py", siblings(&["rejected.py"])),
            ("imports_alone.py", siblings(&["alone.py"])),
        ];
        let vendorable = manifest.vendorable(
            accepted
                .iter()
                .map(|(path, siblings)| (*path, siblings.as_slice())),
        );
        assert_eq!(
            vendorable.into_iter().collect::<Vec<_>>(),
            ["alone.py", "imports_alone.py"]
        );
    }
}
