use std::{
    collections::BTreeSet,
    path::{Component, Path},
};

use anyhow::{Result, bail};
#[cfg(any(target_os = "macos", windows))]
use unicase::UniCase;
#[cfg(any(target_os = "macos", windows))]
use unicode_normalization::UnicodeNormalization as _;

use super::layout;

pub(super) fn program_root(root: &Path, depth: usize) -> Result<String> {
    let components = root
        .components()
        .filter_map(|part| {
            if let Component::Normal(name) = part {
                name.to_str()
            } else {
                None
            }
        })
        .collect::<Vec<_>>();
    if components.len() < depth {
        bail!("a data destination needs more parent directories than the entry module has");
    }
    let suffix = components[components.len() - depth..].join("/");
    Ok(if suffix.is_empty() {
        layout::PROGRAM.to_owned()
    } else {
        format!("{}/{suffix}", layout::PROGRAM)
    })
}

pub(super) fn parents(name: &str, mut each: impl FnMut(&str)) {
    let mut parent = name;
    while let Some((above, _)) = parent.rsplit_once('/') {
        each(above);
        parent = above;
    }
}

pub(super) fn reserve(
    files: &mut BTreeSet<Name>,
    directories: &mut BTreeSet<Name>,
    name: &str,
    directory: bool,
) -> Result<()> {
    let mut conflict = files.contains(&key(name)) || !directory && directories.contains(&key(name));
    parents(name, |parent| {
        conflict |= files.contains(&key(parent));
    });
    if conflict {
        bail!("data destination `{name}` conflicts with bundled file or directory");
    }
    parents(name, |parent| {
        directories.insert(key(parent));
    });
    if directory {
        directories.insert(key(name));
    } else {
        files.insert(key(name));
    }
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
pub(super) type Name = UniCase<String>;
#[cfg(not(any(target_os = "macos", windows)))]
pub(super) type Name = String;

pub(super) fn key(name: &str) -> Name {
    #[cfg(any(target_os = "macos", windows))]
    {
        UniCase::new(name.nfd().collect())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        name.to_owned()
    }
}

pub(super) fn normalize(path: &str) -> Result<String> {
    let drive = path.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        && path.as_bytes().get(1) == Some(&b':');
    if path.is_empty()
        || path.starts_with('/')
        || path.contains(['\\', '\0'])
        || drive
        || cfg!(windows) && path.contains(':')
    {
        bail!("data destination `{path}` must be a relative path using `/` separators");
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|last| *last != "..") => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    Ok(if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    })
}
