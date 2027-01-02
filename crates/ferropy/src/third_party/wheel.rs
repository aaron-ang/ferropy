use std::{borrow::Cow, fs::File, io::Read as _, path::Path};

use anyhow::{Context, Result, bail};
use zip::ZipArchive;

mod placement;

use self::placement::Placement;
use super::{Location, native, record};
use crate::codegen::Sources;

pub(crate) struct Selection {
    pub(crate) depth: usize,
    /// Each file with its directory in the archive and its path there.
    pub(crate) files: Vec<(Location, String, Vec<u8>)>,
    pub(crate) licenses: Vec<(String, Vec<u8>)>,
    /// The compiled extension modules left out, each with its place in the
    /// program unless that is ambiguous.
    pub(crate) extensions: Vec<(String, Option<(Location, String)>)>,
}

pub(crate) fn resources(path: &Path, sources: &Sources) -> Result<Selection> {
    read(path, sources)
        .with_context(|| format!("cannot collect package resources from {}", path.display()))
}

/// Check that the file at `path` is a wheel, whether or not the program needs
/// its resources.
///
/// # Errors
///
/// Returns an error if the file cannot be read or does not hold one wheel.
pub(crate) fn check(path: &Path) -> Result<()> {
    File::open(path)
        .map_err(Into::into)
        .and_then(|file| information(&ZipArchive::new(file)?).map(drop))
        .with_context(|| format!("cannot collect package resources from {}", path.display()))
}

fn information(archive: &ZipArchive<File>) -> Result<String> {
    let records: Vec<_> = archive
        .file_names()
        .flatten()
        .filter(|name| name.ends_with(".dist-info/RECORD") && name.matches('/').count() == 1)
        .map(Cow::into_owned)
        .collect();
    let [record] = &records[..] else {
        bail!("expected one wheel .dist-info/RECORD");
    };
    let info = record.strip_suffix("/RECORD").unwrap();
    if archive.index_for_name(&format!("{info}/WHEEL")).is_none() {
        bail!("expected a wheel {info}/WHEEL");
    }
    Ok(info.to_owned())
}

fn read(path: &Path, sources: &Sources) -> Result<Selection> {
    let mut archive = ZipArchive::new(File::open(path)?)?;
    let info = &information(&archive)?;
    let data = format!("{}.data/", info.strip_suffix(".dist-info").unwrap());
    let mut text = String::new();
    archive
        .by_name(&format!("{info}/RECORD"))?
        .read_to_string(&mut text)?;
    let members = record::entries(&text)?;
    let entries: Vec<_> = members.iter().map(|member| clean(member)).collect();
    let placement = Placement::new(&entries, &data, sources)?;
    let mut files = Vec::new();
    let mut licenses = Vec::new();
    let mut extensions = Vec::new();
    for (member, entry) in members.iter().zip(&entries) {
        let Some(name) = installed_name(entry, &data)? else {
            continue;
        };
        if member.ends_with('/')
            || name.split('/').any(|part| part == "__pycache__")
            || matches!(
                Path::new(name)
                    .extension()
                    .and_then(|suffix| suffix.to_str()),
                Some("py" | "pyw" | "pyi" | "pyc" | "pyo")
            )
            || name.starts_with(&format!("{info}/")) && record::license(info, name).is_none()
        {
            continue;
        }
        let mut file = archive.by_name(member)?;
        if file.is_symlink() {
            bail!("wheel resource `{entry}` is a symbolic link");
        }
        let mut contents = Vec::new();
        file.read_to_end(&mut contents)?;
        if native::is_extension(name, &contents) {
            extensions.push((name.to_owned(), placement.destination(name).ok()));
            continue;
        }
        if let Some(license) = record::license(info, name) {
            let project = info.split('-').next().unwrap_or_default();
            licenses.push((format!("ferropy-licenses/{project}/{license}"), contents));
        } else {
            let (location, destination) = placement.destination(name)?;
            files.push((location, destination, contents));
        }
    }
    Ok(Selection {
        depth: placement.depth,
        files,
        licenses,
        extensions,
    })
}

// `name` without the empty and `.` parts that a path ignores.
fn clean(name: &str) -> String {
    name.split('/')
        .filter(|part| !matches!(*part, "" | "."))
        .collect::<Vec<_>>()
        .join("/")
}

fn installed_name<'a>(entry: &'a str, data: &str) -> Result<Option<&'a str>> {
    let Some(rest) = entry.strip_prefix(data) else {
        return Ok(Some(entry));
    };
    let Some((scheme, name)) = rest.split_once('/') else {
        return Ok(None);
    };
    match scheme {
        "purelib" | "platlib" => Ok(Some(name)),
        "scripts" | "headers" => Ok(None),
        _ => bail!(
            "wheel data scheme `{scheme}` has no program-relative destination; add those files with --add-data SOURCE=DEST"
        ),
    }
}

#[cfg(test)]
mod tests;
