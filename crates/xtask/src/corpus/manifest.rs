//! The corpus manifest, `crates/xtask/corpus.toml`.

use std::{collections::BTreeMap, fs, path::Path};

use anyhow::{Context, Result};
use serde::Deserialize;

/// Where the corpus comes from, and which programs vary or read data files.
#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub(super) struct Manifest {
    pub(super) repository: String,
    /// Why each program's output varies from run to run.
    #[serde(default)]
    pub(super) varying: BTreeMap<String, String>,
    /// The `--add-data` values that build each program with the files it reads.
    #[serde(default)]
    pub(super) add_data: BTreeMap<String, Vec<String>>,
}

impl Manifest {
    /// Read the manifest of the workspace at `workspace`.
    ///
    /// # Errors
    ///
    /// Returns an error if the manifest cannot be read or parsed.
    pub(super) fn load(workspace: &Path) -> Result<Self> {
        let path = workspace.join("crates/xtask/corpus.toml");
        let text =
            fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("cannot parse {}", path.display()))
    }

    /// The data sources listed for the program at `path` that `checkout`
    /// does not have.
    pub(super) fn missing_data(&self, checkout: &Path, path: &str) -> Vec<String> {
        self.add_data
            .get(path)
            .into_iter()
            .flatten()
            .map(|value| {
                value
                    .rsplit_once('=')
                    .map_or(value.as_str(), |(source, _)| source)
            })
            .filter(|source| !checkout.join(source).exists())
            .map(str::to_owned)
            .collect()
    }
}

#[cfg(test)]
mod tests;
