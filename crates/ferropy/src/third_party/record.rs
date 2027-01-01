//! Find the distribution whose `RECORD` lists a file, and the files it
//! installs.

use std::{
    collections::HashMap,
    ffi::OsStr,
    path::{Component, Path, PathBuf},
    str::FromStr as _,
};

use anyhow::{Context as _, Result};
use csv::{ReaderBuilder, Writer};
use mailparse::{MailHeader, MailHeaderMap as _};
use pep508_rs::{PackageName, Requirement, VerbatimUrl};
use ruff_python_ast::Stmt;
use ruff_python_parser as parser;
use serde_json::Value;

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
    recorded: bool,
}

impl Distribution {
    fn project(&self) -> &str {
        let name = self.info.strip_suffix(".dist-info").unwrap_or(&self.info);
        name.rsplit_once('-').map_or(name, |(project, _)| project)
    }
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
                let record = disk::text(&info.join("RECORD"))?;
                let recorded = record.is_some();
                // Some system packages leave out `RECORD`, so only their
                // metadata is known.
                let entries = match record {
                    Some(record) => entries(&record).with_context(|| {
                        format!("cannot read {}", info.join("RECORD").display())
                    })?,
                    None => disk::names(&info)?
                        .iter()
                        .map(|file| format!("{name}/{file}"))
                        .collect(),
                };
                let number = index.distributions.len();
                for entry in &entries {
                    index.owners.entry(root.join(entry)).or_insert(number);
                }
                index.distributions.push(Distribution {
                    root: root.clone(),
                    info: name,
                    entries,
                    recorded,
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

    /// The distribution of `project` that the interpreter finds first.
    pub(super) fn find(&self, project: &PackageName) -> Option<usize> {
        self.distributions.iter().position(|distribution| {
            PackageName::from_str(distribution.project()).is_ok_and(|name| name == *project)
        })
    }

    /// The name that distribution `number` installs itself under.
    pub(super) fn project(&self, number: usize) -> &str {
        self.distributions[number].project()
    }

    /// Whether distribution `number` lists its files.
    pub(super) fn recorded(&self, number: usize) -> bool {
        self.distributions[number].recorded
    }

    /// Whether distribution `number` has an extension module.
    pub(super) fn compiled(&self, number: usize) -> bool {
        self.distributions[number].entries.iter().any(|entry| {
            let extension = Path::new(entry).extension().and_then(OsStr::to_str);
            matches!(extension, Some("so" | "pyd"))
        })
    }

    /// What distribution `number` requires, each as its requirement or, if it
    /// is not valid, its text.
    pub(super) fn requirements(&self, number: usize) -> Result<Vec<Result<Requirement, String>>> {
        let distribution = &self.distributions[number];
        let path = distribution.root.join(&distribution.info).join("METADATA");
        let Some(metadata) = disk::read(&path)? else {
            return Ok(Vec::new());
        };
        let (headers, _) = mailparse::parse_headers(&metadata)
            .with_context(|| format!("cannot read {}", path.display()))?;
        Ok(headers
            .get_all_values("Requires-Dist")
            .into_iter()
            .map(|text| Requirement::from_str(&text).map_err(|_| text))
            .collect())
    }

    /// The files of distribution `number` that describe it, by archive name.
    pub(super) fn metadata(&self, number: usize) -> Result<Vec<(PathBuf, String)>> {
        let mut files = self.files(number)?;
        let info = Path::new(&self.distributions[number].info);
        files.retain(|(_, name)| Path::new(name).starts_with(info));
        Ok(files)
    }

    /// The files of distribution `number` that the interpreter can use, by
    /// archive name, with copies of its license files under
    /// `ferropy-licenses/<project>/`. Bytecode stays out, as the interpreter
    /// compiles the source again. Extension modules and the shared libraries
    /// they or `ctypes` load stay in, in the layout that their search paths
    /// expect. What tells where the distribution was installed from stays out,
    /// so that the binary does not reveal the builder's directories.
    pub(super) fn files(&self, number: usize) -> Result<Vec<(PathBuf, String)>> {
        let distribution = &self.distributions[number];
        let info = distribution.info.as_str();
        let project = distribution.project();
        let finders = finders(distribution)?;
        let mut files = Vec::new();
        for entry in &distribution.entries {
            if is_bytecode(entry)
                || names_source(info, entry)
                || finders.contains(entry)
                || !disk::is_plain(&distribution.root, Path::new(entry))?
            {
                continue;
            }
            let path = distribution.root.join(entry);
            // PEP 639 puts license files in `licenses/`; older wheels put
            // them at the top of `.dist-info`.
            if let Some(license) = license(info, entry) {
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

// The modules that the `.pth` files of an editable install import, which map it
// to its source.
fn finders(distribution: &Distribution) -> Result<Vec<String>> {
    let root = &distribution.root;
    let path = root.join(&distribution.info).join("direct_url.json");
    let Some(text) = disk::text(&path)? else {
        return Ok(Vec::new());
    };
    let url: Value =
        serde_json::from_str(&text).with_context(|| format!("cannot read {}", path.display()))?;
    let mut finders = Vec::new();
    if url["dir_info"]["editable"] == true {
        for entry in distribution.entries.iter().filter(|entry| is_pth(entry)) {
            let text = disk::text(&root.join(entry))?.unwrap_or_default();
            finders.extend(text.lines().flat_map(imports));
        }
    }
    Ok(finders)
}

// Report whether `entry` names the directory that the distribution with the
// metadata directory `info` was installed from or, as a bill of materials does,
// built in.
fn names_source(info: &str, entry: &str) -> bool {
    let described = entry
        .strip_prefix(info)
        .and_then(|rest| rest.strip_prefix('/'));
    described.map_or_else(
        || is_pth(entry),
        |name| {
            matches!(name, "direct_url.json" | "uv_cache.json" | "uv_build.json")
                || name.starts_with("sboms/")
        },
    )
}

// The files of the modules that a line of a `.pth` file imports. `site` runs the
// lines that start with `import` and takes the others as directories.
fn imports(line: &str) -> Vec<String> {
    if !line.starts_with("import ") && !line.starts_with("import\t") {
        return Vec::new();
    }
    let Ok(module) = parser::parse_module(line) else {
        return Vec::new();
    };
    module
        .suite()
        .iter()
        .filter_map(Stmt::as_import_stmt)
        .flat_map(|import| &import.names)
        .map(|alias| format!("{}.py", alias.name.replace('.', "/")))
        .collect()
}

// Report whether a requirement names a file or a directory as its source.
fn is_local(requirement: &str) -> bool {
    requirement.split_once('@').is_some_and(|(_, source)| {
        !source.contains("://") || source.to_ascii_lowercase().contains("file:")
    })
}

// Report whether a recorded path names a file that `site` runs, which the
// binary does not.
fn is_pth(path: &str) -> bool {
    !path.contains('/')
        && Path::new(path)
            .extension()
            .is_some_and(|extension| extension == "pth")
}

/// Remove the builder's directories from the `contents` of the bundled file
/// `name`: the local source of a requirement in `METADATA`, and the files outside
/// `site-packages` in `RECORD`.
///
/// # Errors
///
/// Returns an error if `METADATA` or `RECORD` cannot be read.
pub(crate) fn without_local_paths(name: &str, contents: Vec<u8>) -> Result<Vec<u8>> {
    let clean = match name.rsplit_once('/') {
        Some((directory, "METADATA")) if directory.ends_with(".dist-info") => {
            without_local_requirements(contents)
        }
        Some((directory, "RECORD")) if directory.ends_with(".dist-info") => {
            without_outside_files(&contents)
        }
        _ => Ok(contents),
    };
    clean.with_context(|| format!("cannot read {name}"))
}

fn without_outside_files(record: &[u8]) -> Result<Vec<u8>> {
    let mut reader = ReaderBuilder::new().has_headers(false).from_reader(record);
    let mut writer = Writer::from_writer(Vec::new());
    for row in reader.records() {
        let row = row?;
        if row.get(0).is_some_and(is_inside) {
            writer.write_record(&row)?;
        }
    }
    Ok(writer.into_inner()?)
}

fn without_local_requirements(contents: Vec<u8>) -> Result<Vec<u8>> {
    let (headers, body) = mailparse::parse_headers(&contents)?;
    let local = |header: &MailHeader| {
        header.get_key_ref().eq_ignore_ascii_case("Requires-Dist") && is_local(&header.get_value())
    };
    if !headers.iter().any(local) {
        return Ok(contents);
    }
    let mut kept = Vec::with_capacity(contents.len());
    for header in &headers {
        if !local(header) {
            kept.extend(header.get_key_raw());
            kept.extend(b": ");
            kept.extend(header.get_value_raw());
            kept.push(b'\n');
        } else if let Ok(mut requirement) =
            // One that does not parse has no part that is known to be safe.
            Requirement::<VerbatimUrl>::from_str(&header.get_value())
        {
            requirement.version_or_url = None;
            kept.extend(format!("Requires-Dist: {requirement}\n").bytes());
        }
    }
    kept.push(b'\n');
    kept.extend(&contents[body..]);
    Ok(kept)
}

pub(super) fn license<'a>(info: &str, entry: &'a str) -> Option<&'a str> {
    entry
        .strip_prefix(info)?
        .strip_prefix('/')
        .and_then(|rest| {
            rest.strip_prefix("licenses/").or_else(|| {
                let upper = rest.to_uppercase();
                let named = ["LICENSE", "LICENCE", "COPYING", "NOTICE"]
                    .iter()
                    .any(|prefix| upper.starts_with(prefix));
                (named && !rest.contains('/')).then_some(rest)
            })
        })
}

pub(super) fn entries(record: &str) -> csv::Result<Vec<String>> {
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
