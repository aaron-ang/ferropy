use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use anyhow::{Context, Result, bail};

use crate::{codegen::Sources, third_party::Location};

use super::installed_name;

pub(super) struct Placement {
    pub(super) depth: usize,
    // Where the archive has the files of each directory of the wheel.
    directories: BTreeMap<String, BTreeSet<(Location, String)>>,
}

impl Placement {
    pub(super) fn new(entries: &[String], data: &str, sources: &Sources) -> Result<Self> {
        let names = entries
            .iter()
            .filter_map(|entry| installed_name(entry, data).transpose())
            .collect::<Result<Vec<_>>>()?;
        let mut depths = BTreeSet::new();
        let mut placement = Self {
            depth: 0,
            directories: BTreeMap::new(),
        };
        let paths = sources.modules.iter().map(|path| path.as_std_path()).chain(
            sources
                .files
                .iter()
                .filter(|file| file.location == Location::Program && !file.name.ends_with('/'))
                .map(|file| file.path.as_path()),
        );
        for module in paths {
            let matched = names
                .iter()
                .filter(|name| {
                    Path::new(name)
                        .extension()
                        .is_some_and(|extension| extension == "py")
                        && module.ends_with(name)
                })
                .max_by_key(|name| name.split('/').count());
            let Some(name) = matched else { continue };
            let base = module.ancestors().nth(name.split('/').count()).unwrap();
            let depth = sources
                .root
                .as_std_path()
                .strip_prefix(base)
                .map_or(0, |relative| relative.components().count());
            depths.insert(depth);
            let local = module
                .strip_prefix(&sources.root)?
                .to_str()
                .context("a source path is not UTF-8")?
                .replace('\\', "/");
            placement.add(
                Location::Program,
                name.rsplit_once('/').map_or("", |(parent, _)| parent),
                local.rsplit_once('/').map_or("", |(parent, _)| parent),
            );
        }
        for file in &sources.files {
            let name = file.name.as_str();
            // An editable install has its metadata apart from its source.
            let metadata = name
                .split_once('/')
                .is_some_and(|(top, _)| top.ends_with(".dist-info"));
            if file.location != Location::Licenses
                && !metadata
                && !name.ends_with('/')
                && names.contains(&name)
            {
                let directory = name.rsplit_once('/').map_or("", |(parent, _)| parent);
                placement.add(file.location, directory, directory);
            }
        }
        if placement.directories.is_empty() {
            bail!(
                "wheel source paths do not identify one installation root; leave out this wheel and add its resources with --add-data SOURCE=DEST"
            );
        }
        placement.depth = depths.last().copied().unwrap_or(0);
        Ok(placement)
    }

    fn add(&mut self, location: Location, source: &str, destination: &str) {
        let mut source = source.to_owned();
        let mut destination = destination.to_owned();
        loop {
            self.directories
                .entry(source.clone())
                .or_default()
                .insert((location, destination.clone()));
            if source.is_empty() {
                break;
            }
            source = source
                .rsplit_once('/')
                .map_or("", |(parent, _)| parent)
                .to_owned();
            destination = if destination.is_empty() {
                "..".to_owned()
            } else if destination.rsplit('/').next() == Some("..") {
                format!("{destination}/..")
            } else {
                destination
                    .rsplit_once('/')
                    .map_or("", |(parent, _)| parent)
                    .to_owned()
            };
        }
    }

    pub(super) fn destination(&self, name: &str) -> Result<(Location, String)> {
        let matched = self
            .directories
            .iter()
            .filter_map(|(source, destinations)| {
                let relative = if source.is_empty() {
                    Some(name)
                } else {
                    name.strip_prefix(source)?.strip_prefix('/')
                }?;
                Some((source.len(), destinations, relative))
            })
            .max_by_key(|(length, _, _)| *length);
        let Some((_, destinations, relative)) = matched else {
            let name = format!("{}{name}", "../".repeat(self.depth));
            return Ok((Location::Program, name));
        };
        if destinations.len() != 1 {
            bail!(
                "wheel resource `{name}` has more than one possible bundled directory; leave out this wheel and add its resources with --add-data SOURCE=DEST"
            );
        }
        let (location, destination) = destinations.first().unwrap();
        let name = if destination.is_empty() {
            relative.to_owned()
        } else {
            format!("{destination}/{relative}")
        };
        Ok((*location, name))
    }
}
