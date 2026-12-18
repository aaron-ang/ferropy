//! Find the modules a program imports, and the files beside it that it
//! imports, from the syntax alone.

use std::{
    collections::{BTreeSet, HashSet},
    fs,
    path::Path,
};

use anyhow::{Context, Result};
use ruff_python_ast::{
    Stmt,
    visitor::{self, Visitor},
};
use ruff_python_stdlib::sys;
use serde::{Deserialize, Serialize};

/// Where an imported module comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
pub(super) enum Origin {
    StandardLibrary,
    ThirdParty,
    /// The corpus itself, through a relative import or a module beside the
    /// program or at the corpus root.
    FirstParty,
}

impl Origin {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::StandardLibrary => "standard library",
            Self::ThirdParty => "third party",
            Self::FirstParty => "first party",
        }
    }
}

/// A module and where it comes from.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
pub(super) struct Module {
    pub(super) name: String,
    pub(super) origin: Origin,
}

/// The modules a program imports, each once.
#[derive(Default, Deserialize, Serialize)]
pub(super) struct Profile {
    pub(super) imports: Vec<Module>,
    /// The files in `root` of the first-party modules the program imports
    /// from its own directory, by path with `/` separators, sorted. Python
    /// resolves them when it runs the program, so they must come along with
    /// it.
    pub(super) siblings: Vec<String>,
}

/// Profile the program at `path` in `root` for Python 3.`minor`. A program
/// that cannot be read as UTF-8 or does not parse has an empty profile.
///
/// # Errors
///
/// Returns an error if the program has no parent directory.
pub(super) fn profile(root: &Path, path: &str, minor: u8) -> Result<Profile> {
    let file = root.join(path);
    let Ok(source) = fs::read_to_string(&file) else {
        return Ok(Profile::default());
    };
    let Ok(parsed) = ruff_python_parser::parse_module(&source) else {
        return Ok(Profile::default());
    };
    let mut collector = Collector::default();
    collector.visit_body(parsed.suite());

    let dir = file.parent().context("a program has a parent")?;
    let mut imports: Vec<_> = collector
        .imported
        .iter()
        .map(|name| Module {
            name: name.clone(),
            origin: origin(root, dir, name, minor),
        })
        .collect();
    imports.sort();
    let siblings = collector
        .imported
        .iter()
        .chain(&collector.submodules)
        .filter_map(|module| sibling(root, dir, module))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();
    Ok(Profile { imports, siblings })
}

/// The path in `root` of the file that defines `module`, imported by a
/// program in `dir`, if Python finds it beside the program. Package markers
/// do not count, as vendoring keeps those of every vendored program's
/// directories.
fn sibling(root: &Path, dir: &Path, module: &str) -> Option<String> {
    let dotted = module.trim_start_matches('.');
    // A relative module climbs one directory for each dot after the first.
    let mut path = dir.to_owned();
    for _ in 1..module.len() - dotted.len() {
        path = path.parent()?.to_owned();
    }
    for part in dotted.split('.').filter(|part| !part.is_empty()) {
        let file = path.join(format!("{part}.py"));
        if file.is_file() {
            // Any further parts name attributes of the module.
            let relative = file.strip_prefix(root).ok()?.to_str()?;
            return Some(relative.replace('\\', "/"));
        }
        path.push(part);
        if !path.is_dir() {
            return None;
        }
    }
    None
}

/// Where `module`, imported by a program in `dir`, comes from. A module
/// beside the program shadows the standard library, as it does when Python
/// runs the program.
fn origin(root: &Path, dir: &Path, module: &str, minor: u8) -> Origin {
    let top = module.split('.').next().unwrap_or(module);
    let exists = |dir: &Path| dir.join(top).is_dir() || dir.join(format!("{top}.py")).is_file();
    if top.is_empty() || exists(dir) {
        Origin::FirstParty
    // ruff's list leaves out `__future__`, which is a real module too.
    } else if top == "__future__" || sys::is_known_standard_library(minor, top) {
        Origin::StandardLibrary
    } else if exists(root) {
        Origin::FirstParty
    } else {
        Origin::ThirdParty
    }
}

#[derive(Default)]
struct Collector {
    /// The modules imported, relative ones with their leading dots.
    imported: HashSet<String>,
    /// The modules `from a import b` may import: the submodule `a.b`.
    submodules: HashSet<String>,
}

impl<'a> Visitor<'a> for Collector {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::Import(import) => {
                for alias in &import.names {
                    self.imported.insert(alias.name.to_string());
                }
            }
            Stmt::ImportFrom(import) => {
                let dots = ".".repeat(import.level as usize);
                let module = format!(
                    "{dots}{}",
                    import.module.as_ref().map_or("", |module| module.as_str())
                );
                let separator = if module.ends_with('.') { "" } else { "." };
                for alias in &import.names {
                    if &alias.name != "*" {
                        self.submodules
                            .insert(format!("{module}{separator}{}", alias.name));
                    }
                }
                self.imported.insert(module);
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process};

    use super::*;

    #[test]
    fn finds_imports_and_siblings() {
        let dir = env::temp_dir().join(format!("xtask-profile-{}", process::id()));
        fs::create_dir_all(dir.join("graphs/pkg")).unwrap();
        for file in [
            "graphs/helper.py",
            "graphs/pkg/__init__.py",
            "graphs/pkg/mod.py",
        ] {
            fs::write(dir.join(file), "").unwrap();
        }
        let source = "\
import math
import helper
import numpy as np
from pkg import mod
from pkg import missing
";
        fs::write(dir.join("graphs/program.py"), source).unwrap();
        let profile = profile(&dir, "graphs/program.py", 14).unwrap();
        fs::remove_dir_all(&dir).unwrap();
        let imports: Vec<_> = profile
            .imports
            .iter()
            .map(|module| format!("{} {}", module.origin.label(), module.name))
            .collect();
        assert_eq!(
            imports,
            [
                "first party helper",
                "standard library math",
                "third party numpy",
                "first party pkg",
            ]
        );
        assert_eq!(profile.siblings, ["graphs/helper.py", "graphs/pkg/mod.py"]);
    }
}
