mod include;
mod paths;

pub use include::DataInclude;

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::PathBuf,
};

use anyhow::{Result, bail};

use crate::{codegen::Sources, third_party};

pub(super) const LICENSES: &str = "ferropy-licenses/";

pub(super) fn archive_name(prefix: &str, name: &str) -> String {
    if name.starts_with(LICENSES) {
        name.to_owned()
    } else {
        format!("{prefix}{name}")
    }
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
        extensions: Vec<(String, Option<String>)>,
        sources: &Sources,
    ) -> Result<()> {
        for (name, destination) in extensions {
            let destination = destination.as_deref().map(paths::normalize).transpose()?;
            if destination.is_some_and(|destination| {
                self.files.contains_key(&destination)
                    || sources
                        .files
                        .iter()
                        .any(|(_, bundled)| *bundled == destination)
            }) {
                continue;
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

pub(super) fn collect(
    sources: &Sources,
    includes: &[DataInclude],
    wheels: &[PathBuf],
) -> Result<Resources> {
    let mut resources = Resources::default();
    let mut licenses = BTreeMap::new();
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
        for (name, contents) in selection.files {
            resources.add(&name, contents)?;
        }
    }
    resources.root = Some(paths::program_root(
        sources.root.as_std_path(),
        resources.depth,
    )?);
    let prefix = resources.prefix();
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
            .filter(|(_, name)| !name.ends_with('/'))
            .map(|(_, name)| archive_name(&prefix, name)),
    );
    let mut directories = BTreeSet::new();
    for file in &files {
        paths::parents(file, |parent| {
            directories.insert(parent.to_owned());
        });
    }
    directories.extend(
        sources
            .files
            .iter()
            .filter(|(_, name)| name.ends_with('/'))
            .map(|(_, name)| archive_name(&prefix, name.trim_end_matches('/'))),
    );
    let mut files = files.iter().map(|name| paths::key(name)).collect();
    let mut directories = directories.iter().map(|name| paths::key(name)).collect();
    let mut mapped_directories = BTreeSet::new();
    for name in resources.directories {
        let archive = paths::normalize(&format!("{prefix}{name}"))?;
        paths::reserve(&mut files, &mut directories, &archive, true)?;
        mapped_directories.insert(format!("{archive}/"));
    }
    let mut mapped = BTreeMap::new();
    let mut program_files = BTreeMap::new();
    for (name, contents) in resources.files {
        let archive = paths::normalize(&format!("{prefix}{name}"))?;
        if !archive.starts_with(&format!("{}/", layout::PROGRAM)) {
            bail!("data destination `{name}` lies outside the program");
        }
        if program_files.insert(archive.clone(), contents).is_some() {
            bail!("more than one data file maps to `{archive}`");
        }
    }
    program_files.extend(licenses);
    for (archive, contents) in program_files {
        if let Some((path, _)) = sources
            .files
            .iter()
            .find(|(_, existing)| archive_name(&prefix, existing) == archive)
            && fs::read(path)? == contents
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
