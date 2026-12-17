//! Tell which compiled extension modules the embedded interpreter loads.

use std::path::{Path, PathBuf};

use anyhow::Result;

use super::disk;

/// What the embedded interpreter loads compiled code for.
pub(crate) struct Target {
    /// `importlib.machinery.EXTENSION_SUFFIXES`, in the order `CPython`
    /// tries them.
    pub(crate) suffixes: Vec<String>,
    /// Whether the interpreter is free-threaded, as `Py_GIL_DISABLED`
    /// tells.
    pub(crate) free_threaded: bool,
}

/// The suffix of the stable ABI that free-threaded `CPython` lists, though
/// it cannot run modules built for it.
const ABI3: &str = ".abi3.so";

/// An extension module that an import finds.
pub(super) enum Extension {
    /// A file the interpreter loads, by its path.
    Loads(PathBuf),
    /// A file the interpreter cannot run, with the reason.
    Refused(String),
}

impl Target {
    /// Find the extension module `stem` in `directory` as `CPython`'s
    /// `FileFinder` does: a package's `__init__` before a module, and an
    /// extension module before source of the same name, each only as a
    /// file. The package or module must match `stem` in case. A package
    /// with an `__init__` in source or bytecode has no extension module;
    /// Windows also reads source from `.pyw` files.
    ///
    /// # Errors
    ///
    /// Returns an error if `directory` cannot be read.
    pub(super) fn find(&self, directory: &Path, stem: &str) -> Result<Option<Extension>> {
        let names = disk::names(directory)?;
        let package = directory.join(stem);
        if names.iter().any(|name| name == stem) && disk::is_dir(&package)? {
            let inside = disk::names(&package)?;
            if let Some(found) = self.pick(&package, &inside, "__init__")? {
                return Ok(Some(found));
            }
            for name in &inside {
                let source = name == "__init__.py"
                    || name == "__init__.pyc"
                    || cfg!(windows) && name == "__init__.pyw";
                if source && disk::is_file(&package.join(name))? {
                    return Ok(None);
                }
            }
        }
        self.pick(directory, &names, stem)
    }

    fn pick(&self, directory: &Path, names: &[String], stem: &str) -> Result<Option<Extension>> {
        for suffix in &self.suffixes {
            let name = format!("{stem}{suffix}");
            let path = directory.join(&name);
            if !names.contains(&name) || !disk::is_file(&path)? {
                continue;
            }
            return Ok(Some(if self.free_threaded && suffix == ABI3 {
                Extension::Refused(format!(
                    "`{name}`, a compiled extension module for the stable ABI, which \
                     free-threaded CPython cannot run"
                ))
            } else {
                Extension::Loads(path)
            }));
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests;
