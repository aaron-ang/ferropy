//! Find the modules a program imports, from the syntax alone.

use std::{collections::HashSet, fs, path::Path};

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
    Ok(Profile { imports })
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
                self.imported.insert(module);
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }
}

#[cfg(test)]
mod tests;
