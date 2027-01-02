mod include;
mod paths;

pub use include::DataInclude;

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Result, bail};

use self::paths::Name;
use crate::{
    codegen::Sources,
    third_party::{self, Location},
};

pub(super) const LICENSES: &str = "ferropy-licenses/";

pub(super) fn archive_name(prefix: &str, location: Location, name: &str) -> String {
    match location {
        Location::Program => format!("{prefix}{name}"),
        Location::Site(number) => format!("{}/{number}/{name}", layout::SITES),
        Location::Licenses => format!("{LICENSES}{name}"),
    }
}

// Where the archive holds the added file `archive`, or the added directory if it
// ends with a slash: where the program finds it relative to the entry module
// and, in a directory of an installed package, in each part of the package,
// since any of them may read it. `directories` are those without added data.
fn destinations(
    sources: &Sources,
    prefix: &str,
    directories: &BTreeSet<Name>,
    archive: String,
    module: bool,
) -> Vec<String> {
    let Some(name) = archive.strip_prefix(prefix) else {
        return vec![archive];
    };
    let mut locations: BTreeSet<_> = sources.files.iter().map(|file| file.location).collect();
    locations.remove(&Location::Licenses);
    locations.insert(Location::Program);
    let mut holders = BTreeSet::new();
    paths::parents(name, |parent| {
        if holders.is_empty() {
            holders.extend(locations.iter().copied().filter(|&location| {
                directories.contains(&paths::key(&archive_name(prefix, location, parent)))
            }));
        }
    });
    // A module in the program's directory would hide the package.
    if holders.is_empty() || !module {
        holders.insert(Location::Program);
    }
    holders
        .into_iter()
        .map(|location| archive_name(prefix, location, name))
        .collect()
}

#[path = "../../host/src/layout.rs"]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "the host reads the program location; the compiler writes it"
    )
)]
pub(super) mod layout;

#[derive(Default)]
pub(super) struct Resources {
    pub(super) depth: usize,
    pub(super) files: BTreeMap<String, Vec<u8>>,
    pub(super) directories: BTreeSet<String>,
    root: Option<String>,
}

impl Resources {
    pub(super) fn prefix(&self) -> String {
        format!("{}/", self.root.as_deref().unwrap_or(layout::PROGRAM))
    }

    fn add(&mut self, name: &str, contents: Vec<u8>) -> Result<()> {
        let name = self.location(name)?;
        if self.files.insert(name.clone(), contents).is_some() {
            bail!("more than one data file maps to `{name}`");
        }
        Ok(())
    }

    fn directory(&mut self, name: &str) -> Result<()> {
        let name = self.location(name)?;
        self.directories.insert(name);
        Ok(())
    }

    // Warn about each extension module a wheel left out that the program does
    // not bundle in its place.
    fn warn_left_out(
        &self,
        extensions: Vec<(String, Option<(Location, String)>)>,
        sources: &Sources,
    ) -> Result<()> {
        for (name, destination) in extensions {
            if let Some((location, destination)) = destination {
                let destination = paths::normalize(&destination)?;
                if self.files.contains_key(&destination)
                    || sources
                        .files
                        .iter()
                        .any(|file| file.location == location && file.name == destination)
                {
                    continue;
                }
            }
            eprintln!(
                "warning: --data-from-wheel leaves out `{name}`, a compiled extension module; \
                 bundle it with --add-data if the program needs it"
            );
        }
        Ok(())
    }

    fn location(&mut self, name: &str) -> Result<String> {
        let name = paths::normalize(name)?;
        self.depth = self
            .depth
            .max(name.split('/').take_while(|part| *part == "..").count());
        Ok(name)
    }
}

/// Check that the data a build names exists, since a program that compiles
/// entirely to Rust never collects it.
pub(super) fn check(includes: &[DataInclude], wheels: &[PathBuf]) -> Result<()> {
    for include in includes {
        include::check(include)?;
    }
    for wheel in wheels {
        third_party::check_wheel(wheel)?;
    }
    Ok(())
}

fn has_module_suffix(name: &str) -> bool {
    matches!(
        Path::new(name).extension().and_then(OsStr::to_str),
        Some("py" | "pyc" | "so" | "pyd")
    )
}

fn is_module(name: &str, contents: &[u8]) -> bool {
    let compiled = matches!(
        Path::new(name).extension().and_then(OsStr::to_str),
        Some("so" | "pyd")
    );
    has_module_suffix(name) && (!compiled || third_party::is_extension(name, contents))
}

// The path that the file `name` imports as, if its name is a module's, and
// whether it initializes a package.
fn import_path(name: &str) -> Option<(&str, bool)> {
    if !has_module_suffix(name) {
        return None;
    }
    let start = name.rfind('/').map_or(0, |slash| slash + 1);
    let path = &name[..start + name[start..].find('.')?];
    Some(match path.strip_suffix("/__init__") {
        Some(package) => (package, true),
        None => (path, false),
    })
}

// Reject an added file that differs from an installed one of the same name, and
// an added module that would hide an installed module or a part of a package.
// CPython takes a shared library for a module by its name alone. `archives` is
// where the file goes.
fn check_added(
    sources: &Sources,
    prefix: &str,
    archive: &str,
    archives: &[String],
    contents: &[u8],
) -> Result<()> {
    let Some(name) = archive.strip_prefix(prefix) else {
        return Ok(());
    };
    let added = import_path(name);
    for file in &sources.files {
        if file.location == Location::Licenses {
            continue;
        }
        let conflict = if paths::key(&file.name) == paths::key(name) {
            // A second copy of a module would hide the installed one, which
            // may read files beside it.
            let moved =
                added.is_some() && archives != [archive_name(prefix, file.location, &file.name)];
            moved || fs::read(&file.path)? != contents
        } else if let Some((path, initializer)) = added {
            let path = paths::key(path);
            let mut same =
                import_path(&file.name).is_some_and(|(other, _)| paths::key(other) == path);
            if !initializer {
                paths::parents(&file.name, |parent| same |= paths::key(parent) == path);
            }
            same
        } else {
            false
        };
        if conflict {
            bail!(
                "data destination `{name}` conflicts with the bundled file `{}`",
                file.name
            );
        }
    }
    if archives.len() > 1 && added.is_some_and(|(_, initializer)| initializer) {
        bail!("data destination `{name}` would hide the other directories of its package");
    }
    Ok(())
}

// The files and directories that the archive holds without the added data.
fn bundled(sources: &Sources, prefix: &str) -> Result<(BTreeSet<Name>, BTreeSet<Name>)> {
    let mut files = BTreeSet::from([format!("{prefix}__main__.py")]);
    for module in &sources.modules {
        let relative = module
            .strip_prefix(&sources.root)?
            .as_str()
            .replace('\\', "/");
        files.insert(format!("{prefix}{relative}"));
    }
    files.extend(
        sources
            .embedded
            .iter()
            .map(|(name, _)| format!("{prefix}{name}")),
    );
    files.extend(
        sources
            .files
            .iter()
            .filter(|file| !file.name.ends_with('/'))
            .map(|file| archive_name(prefix, file.location, &file.name)),
    );
    let mut directories = BTreeSet::new();
    for file in &files {
        paths::parents(file, |parent| {
            directories.insert(parent.to_owned());
        });
    }
    for file in sources.files.iter().filter(|file| file.name.ends_with('/')) {
        let name = archive_name(prefix, file.location, &file.name);
        paths::parents(&name, |parent| {
            directories.insert(parent.to_owned());
        });
    }
    let keys = |names: BTreeSet<String>| names.iter().map(|name| paths::key(name)).collect();
    Ok((keys(files), keys(directories)))
}

pub(super) fn collect(
    sources: &Sources,
    includes: &[DataInclude],
    wheels: &[PathBuf],
) -> Result<Resources> {
    let mut resources = Resources::default();
    let mut licenses = BTreeMap::new();
    let mut placed = BTreeMap::new();
    for include in includes {
        include::collect(include, &mut resources)?;
    }
    for wheel in wheels {
        let selection = third_party::wheel_resources(wheel, sources)?;
        resources.depth = resources.depth.max(selection.depth);
        resources.warn_left_out(selection.extensions, sources)?;
        for (name, contents) in selection.licenses {
            let name = paths::normalize(&name)?;
            if let Some(previous) = licenses.insert(name.clone(), contents.clone())
                && previous != contents
            {
                bail!("more than one license maps to `{name}`");
            }
        }
        for (location, name, contents) in selection.files {
            let name = if location == Location::Program {
                resources.location(&name)?
            } else {
                paths::normalize(&name)?
            };
            if placed.insert((location, name.clone()), contents).is_some() {
                bail!("more than one data file maps to `{name}`");
            }
        }
    }
    resources.root = Some(paths::program_root(
        sources.root.as_std_path(),
        resources.depth,
    )?);
    let prefix = resources.prefix();
    let (mut files, mut directories) = bundled(sources, &prefix)?;
    let installed = directories.clone();
    let mut mapped_directories = BTreeSet::new();
    for name in resources.directories {
        let archive = paths::normalize(&format!("{prefix}{name}"))?;
        let archive = format!("{archive}/");
        for archive in destinations(sources, &prefix, &installed, archive, false) {
            let name = archive.trim_end_matches('/');
            paths::reserve(&mut files, &mut directories, name, true)?;
            mapped_directories.insert(archive);
        }
    }
    let mut mapped = BTreeMap::new();
    let mut program_files = BTreeMap::new();
    for (name, contents) in resources.files {
        let archive = paths::normalize(&format!("{prefix}{name}"))?;
        if !archive.starts_with(&format!("{}/", layout::PROGRAM)) {
            bail!("data destination `{name}` lies outside the program");
        }
        let module = is_module(&archive, &contents);
        let archives = destinations(sources, &prefix, &installed, archive.clone(), module);
        check_added(sources, &prefix, &archive, &archives, &contents)?;
        for archive in archives {
            if program_files
                .insert(archive.clone(), contents.clone())
                .is_some()
            {
                bail!("more than one data file maps to `{archive}`");
            }
        }
    }
    for ((location, name), contents) in placed {
        let archive = paths::normalize(&archive_name(&prefix, location, &name))?;
        if let Some(previous) = program_files.insert(archive, contents.clone())
            && (location == Location::Program || previous != contents)
        {
            bail!("more than one data file maps to `{name}`");
        }
    }
    program_files.extend(licenses);
    for (archive, contents) in program_files {
        if let Some(file) = sources
            .files
            .iter()
            .find(|file| archive_name(&prefix, file.location, &file.name) == archive)
            && fs::read(&file.path)? == contents
        {
            continue;
        }
        paths::reserve(&mut files, &mut directories, &archive, false)?;
        mapped.insert(archive, contents);
    }
    resources.files = mapped;
    resources.directories = mapped_directories;
    Ok(resources)
}

#[cfg(test)]
mod tests;
