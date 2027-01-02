//! Tell which compiled extension modules the embedded interpreter loads,
//! and check that each one it reaches can load: built for the
//! interpreter's platform, calling only the C API it exports, and needing
//! only shared libraries that the archive holds or that every system has.
//!
//! Which libraries every system has comes from the tools that repair wheels
//! for each platform: auditwheel's manylinux policies on Linux, delocate's
//! rule on macOS, and delvewheel's lists of system DLLs on Windows. Windows
//! wheels may also need the Visual C++ runtime, which delvewheel vendors but
//! unrepaired wheels expect installed, as `CPython` does.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, anyhow};
use lddtree::DependencyAnalyzer;
use object::{
    Architecture, BinaryFormat, File, FileKind, NameOrOrdinal, Object as _, ObjectSymbol as _,
    read::macho::{FatArch as _, MachOFatFile32, MachOFatFile64},
};
use pep508_rs::MarkerEnvironment;
use ruff_python_ast::PythonVersion;

use super::disk;

/// What the embedded interpreter loads compiled code for.
pub(crate) struct Target {
    /// `importlib.machinery.EXTENSION_SUFFIXES`, in the order `CPython`
    /// tries them.
    suffixes: Vec<String>,
    /// The standard library modules that are built in or frozen, which
    /// `CPython` finds before it searches `sys.path`.
    internal: HashSet<String>,
    /// Whether the interpreter is free-threaded, as `Py_GIL_DISABLED`
    /// tells.
    free_threaded: bool,
    /// The environment that the markers of requirements describe.
    pub(super) markers: MarkerEnvironment,
    /// The prefixes of the functions that initialize an extension module,
    /// which `CPython` looks up by the module's name, in its order.
    hooks: &'static [&'static str],
    format: BinaryFormat,
    architecture: Architecture,
    /// The C API by the file that exports it: an empty name for the
    /// executable, or a DLL's lowercase name.
    exports: HashMap<String, HashSet<String>>,
    /// The libraries the interpreter itself needs on Linux, or ships beside
    /// the binary on Windows, by lowercase name there. macOS has its own
    /// rule.
    present: HashSet<String>,
}

impl Target {
    /// Describe the interpreter of Python `python` whose executable is
    /// `executable`, which tries the extension `suffixes` and holds the
    /// modules `internal` itself. `markers` describes it to requirements, and `beside` lists the libraries that binaries ship
    /// beside them, which export the C API on Windows.
    ///
    /// # Errors
    ///
    /// Returns an error if a file cannot be read as an executable or a
    /// shared library.
    pub(crate) fn new(
        python: PythonVersion,
        executable: &Path,
        beside: &[PathBuf],
        suffixes: Vec<String>,
        internal: HashSet<String>,
        free_threaded: bool,
        markers: MarkerEnvironment,
    ) -> Result<Self> {
        let data = read(executable)?;
        let file = parse(executable, &data)?;
        let mut exports = HashMap::new();
        let mut present = HashSet::new();
        if file.format() == BinaryFormat::Pe {
            for library in beside {
                let name = file_name(library).to_lowercase();
                let data = read(library)?;
                exports.insert(name.clone(), exported(library, &parse(library, &data)?)?);
                present.insert(name);
            }
        } else {
            exports.insert(String::new(), exported(executable, &file)?);
            if file.format() == BinaryFormat::Elf {
                let tree = DependencyAnalyzer::default()
                    .analyze(executable)
                    .with_context(|| format!("cannot read {}", executable.display()))?;
                present.extend(tree.needed);
                present.extend(
                    tree.interpreter
                        .as_deref()
                        .map(|path| file_name(Path::new(path))),
                );
            }
        }
        Ok(Self {
            suffixes,
            internal,
            free_threaded,
            markers,
            hooks: hooks(python),
            format: file.format(),
            architecture: file.architecture(),
            exports,
            present,
        })
    }

    /// Report whether `name` is a module that `CPython` finds before it
    /// searches `sys.path`.
    pub(super) fn holds(&self, name: &str) -> bool {
        self.internal.contains(name)
    }
}

/// The suffix of the stable ABI that free-threaded `CPython` lists, though
/// it cannot run modules built for it.
const ABI3: &str = ".abi3.so";

/// An extension module that an import finds.
#[derive(Clone)]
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

/// The libraries that manylinux wheels may need without shipping them.
const MANYLINUX: &str = include_str!("native/manylinux.txt");

/// The system DLLs that wheels for each Windows architecture may import
/// without shipping them.
const WINDOWS_X64: &str = include_str!("native/windows-x64.txt");
const WINDOWS_ARM64: &str = include_str!("native/windows-arm64.txt");
const WINDOWS_X86: &str = include_str!("native/windows-x86.txt");

/// The families of DLLs that the Visual C++ runtime installs, as
/// delvewheel's `vc_redist` matches them.
const VISUAL_C: &[&str] = &[
    "vcruntime",
    "vccorlib",
    "msvcp",
    "msvcr",
    "concrt",
    "mfc",
    "vcamp",
    "vcomp",
    "ucrtbase",
];

/// The directories of macOS's own libraries, which delocate leaves alone.
const MACOS: &[&str] = &["/usr/lib/", "/System/Library/"];

impl Target {
    /// Check that the interpreter can load the extension module at `path`,
    /// archived as `name` from the search path `root`, with the libraries it
    /// needs. `bundled` holds the canonical path of every installed file
    /// the archive takes. Return what it needs that the archive cannot
    /// serve.
    ///
    /// # Errors
    ///
    /// Returns an error if a file cannot be read, or its libraries cannot be
    /// read as such.
    pub(super) fn check(
        &self,
        path: &Path,
        name: &str,
        root: &Path,
        bundled: &HashSet<PathBuf>,
    ) -> Result<Option<String>> {
        let data = read(path)?;
        let Some(data) = self.slice(path, &data)? else {
            return Ok(Some(format!(
                "`{name}`, a compiled extension module for another platform"
            )));
        };
        // CPython cannot load such a file either.
        let Ok(file) = File::parse(data) else {
            return Ok(Some(format!(
                "`{name}`, which has an extension module's name but is no shared library"
            )));
        };
        if file.format() != self.format || file.architecture() != self.architecture {
            return Ok(Some(format!(
                "`{name}`, a compiled extension module for another platform"
            )));
        }
        if let Some(hooks) = self.uninitialized(path, name, &file)? {
            return Ok(Some(format!(
                "`{name}`, a compiled extension module that does not define {hooks}"
            )));
        }
        let mut missing = self.unexported(&file)?;
        if file.format() == BinaryFormat::Pe
            && let Some(missing) = missing.first()
        {
            return Ok(Some(needs(name, missing)));
        }
        // Inside `root`, the file's own search paths and those that
        // delvewheel's patch adds find libraries, not the build machine's.
        // lddtree confines only ELF lookups to `root` entirely.
        let mut analyzer = DependencyAnalyzer::new(root.to_path_buf());
        if self.format == BinaryFormat::Elf {
            analyzer = analyzer.strict_sysroot(true).use_ld_so_conf(false);
        }
        if self.format == BinaryFormat::Pe {
            let directories: HashSet<_> = bundled
                .iter()
                .filter(|file| {
                    file.extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("dll"))
                })
                .filter_map(|file| file.parent())
                .collect();
            for directory in directories {
                analyzer = analyzer.add_library_path(directory.to_path_buf());
            }
        }
        let tree = analyzer
            .analyze(path)
            .with_context(|| format!("cannot read {}", path.display()))?;
        let mut queue: Vec<&str> = tree.needed.iter().map(String::as_str).collect();
        let mut seen = HashSet::new();
        while let Some(needed) = queue.pop() {
            if !seen.insert(needed) || self.is_present(needed) {
                continue;
            }
            let library = tree.libraries.get(needed);
            let real = library
                .and_then(|library| library.realpath.as_deref())
                .and_then(|real| dunce::canonicalize(real).ok())
                .filter(|real| bundled.contains(real));
            let Some(real) = real else {
                return Ok(Some(format!(
                    "the shared library `{needed}`, which `{name}` loads and its distribution \
                     does not ship"
                )));
            };
            // A library the module loads can provide what the interpreter
            // does not.
            if !missing.is_empty() {
                let data = read(&real)?;
                if let Some(data) = self.slice(&real, &data)?
                    && let Ok(library) = File::parse(data)
                {
                    let exports = exported(&real, &library)?;
                    missing.retain(|name| !exports.contains(name));
                }
            }
            queue.extend(
                library
                    .into_iter()
                    .flat_map(|library| &library.needed)
                    .map(String::as_str),
            );
        }
        Ok(missing.first().map(|missing| {
            let missing = if self.format == BinaryFormat::MachO {
                missing.strip_prefix('_').unwrap_or(missing)
            } else {
                missing
            };
            needs(name, missing)
        }))
    }

    // The slice of a universal Mach-O file for the interpreter's
    // architecture, or the whole of any other file. None if a universal
    // file has no such slice. lddtree reads the build machine's slice of
    // the libraries a module loads, which is the interpreter's, since
    // ferropy builds for the machine it runs on.
    fn slice<'data>(&self, path: &Path, data: &'data [u8]) -> Result<Option<&'data [u8]>> {
        let error = |error| anyhow!("cannot read {}: {error}", path.display());
        let arches = match FileKind::parse(data) {
            Ok(FileKind::MachOFat32) => {
                let fat = MachOFatFile32::parse(data).map_err(error)?;
                fat.arches()
                    .iter()
                    .find(|arch| arch.architecture() == self.architecture)
                    .map(|arch| arch.data(data))
            }
            Ok(FileKind::MachOFat64) => {
                let fat = MachOFatFile64::parse(data).map_err(error)?;
                fat.arches()
                    .iter()
                    .find(|arch| arch.architecture() == self.architecture)
                    .map(|arch| arch.data(data))
            }
            _ => return Ok(Some(data)),
        };
        arches.transpose().map_err(error)
    }

    // The parts of the C API that `file` needs and the interpreter does
    // not export. The C API's names start with `Py` or `_Py`, and an
    // extension module looks them up in the interpreter, or in a library it
    // loads. On Windows it imports them from a DLL named for the release,
    // or from the stable ABI's `python3.dll`, which free-threaded builds
    // lack, so a missing DLL is what it needs. A weak reference may stay
    // unresolved.
    fn unexported(&self, file: &File) -> Result<Vec<String>> {
        if file.format() == BinaryFormat::Pe {
            for import in file.imports()? {
                let import = import?;
                let library = String::from_utf8_lossy(import.library()).to_lowercase();
                let NameOrOrdinal::Name(name) = import.name() else {
                    continue;
                };
                let name = String::from_utf8_lossy(name);
                match self.exports.get(&library) {
                    Some(exports) if !exports.contains(name.as_ref()) => {
                        return Ok(vec![name.into_owned()]);
                    }
                    None if is_python(&library) => return Ok(vec![library]),
                    _ => {}
                }
                if self.free_threaded && library == "python3.dll" {
                    return Ok(vec![library]);
                }
            }
            return Ok(Vec::new());
        }
        let Some(exports) = self.exports.get("") else {
            return Ok(Vec::new());
        };
        let mut missing = Vec::new();
        let symbols: Vec<_> = if file.format() == BinaryFormat::Elf {
            file.dynamic_symbols().collect()
        } else {
            file.symbols().collect()
        };
        for symbol in symbols {
            if !symbol.is_undefined() || symbol.is_weak() {
                continue;
            }
            let Ok(raw) = symbol.name() else {
                continue;
            };
            let name = if file.format() == BinaryFormat::MachO {
                raw.strip_prefix('_').unwrap_or(raw)
            } else {
                raw
            };
            if (name.starts_with("Py") || name.starts_with("_Py")) && !exports.contains(raw) {
                missing.push(raw.to_owned());
            }
        }
        Ok(missing)
    }

    // The functions that could initialize the extension module archived as
    // `name`, in `file` at `path`, if `file` exports none of them.
    fn uninitialized(&self, path: &Path, name: &str, file: &File) -> Result<Option<String>> {
        let Some(initializers) = self.initializers(name) else {
            return Ok(None);
        };
        let exports = exported(path, file)?;
        let mangle = if file.format() == BinaryFormat::MachO {
            "_"
        } else {
            ""
        };
        if initializers
            .iter()
            .any(|initializer| exports.contains(&format!("{mangle}{initializer}")))
        {
            return Ok(None);
        }
        let initializers: Vec<_> = initializers
            .iter()
            .map(|initializer| format!("`{initializer}`"))
            .collect();
        Ok(Some(initializers.join(" or ")))
    }

    // The functions that `CPython` looks up to initialize the extension
    // module archived as `name`, named for its last name, or its package's
    // for an `__init__`. None for a name that is not ASCII, which `CPython`
    // encodes with Punycode, and no check here follows.
    fn initializers(&self, name: &str) -> Option<Vec<String>> {
        let module = module(name)?;
        module.is_ascii().then(|| {
            self.hooks
                .iter()
                .map(|hook| format!("{hook}{module}"))
                .collect()
        })
    }

    // Report whether every system has the library `name`, or the binary
    // ships it.
    fn is_present(&self, name: &str) -> bool {
        match self.format {
            BinaryFormat::Pe => {
                let name = name.to_lowercase();
                let system = match self.architecture {
                    Architecture::Aarch64 => WINDOWS_ARM64,
                    Architecture::I386 => WINDOWS_X86,
                    _ => WINDOWS_X64,
                };
                self.present.contains(&name)
                    || name.starts_with("api-")
                    || name == "combase.dll"
                    || VISUAL_C.iter().any(|family| name.starts_with(family))
                    || listed(system, &name)
            }
            BinaryFormat::MachO => MACOS.iter().any(|directory| name.starts_with(directory)),
            _ => self.present.contains(name) || listed(MANYLINUX, name),
        }
    }
}

/// Report whether the file installed as `name` with contents `data` is a
/// compiled extension module, for any platform and release: whether it
/// exports a function that initializes the module `name` imports as. Other
/// shared libraries, such as those that `ctypes` loads, do not.
pub(crate) fn is_extension(name: &str, data: &[u8]) -> bool {
    let Some(module) = module(name) else {
        return false;
    };
    let data = match FileKind::parse(data) {
        Ok(FileKind::MachOFat32) => MachOFatFile32::parse(data)
            .ok()
            .and_then(|fat| fat.arches().first()?.data(data).ok()),
        Ok(FileKind::MachOFat64) => MachOFatFile64::parse(data)
            .ok()
            .and_then(|fat| fat.arches().first()?.data(data).ok()),
        _ => Some(data),
    };
    let Some(Ok(file)) = data.map(File::parse) else {
        return false;
    };
    let Ok(exports) = file.exports() else {
        return false;
    };
    exports.flatten().any(|export| {
        let NameOrOrdinal::Name(name) = export.name() else {
            return false;
        };
        let name = name.strip_prefix(b"_").unwrap_or(name);
        let Some(rest) = name
            .strip_prefix(b"PyInit")
            .or_else(|| name.strip_prefix(b"PyModExport"))
        else {
            return false;
        };
        if module.is_ascii() {
            rest.strip_prefix(b"_") == Some(module.as_bytes())
        } else {
            // The rest is the name in Punycode, which starts with the name's
            // ASCII characters.
            let ascii: String = module.chars().filter(char::is_ascii).collect();
            rest.strip_prefix(b"U_")
                .and_then(|rest| rest.strip_prefix(ascii.as_bytes()))
                .is_some_and(|rest| ascii.is_empty() || rest.starts_with(b"_"))
        }
    })
}

// The module that an extension module archived as `name` defines: its last
// name, or its package's for an `__init__`.
fn module(name: &str) -> Option<&str> {
    let mut parts = name.rsplit('/');
    let stem = parts.next()?.split('.').next()?;
    if stem == "__init__" {
        parts.next()
    } else {
        Some(stem)
    }
}

// The prefixes of the functions that initialize an extension module on
// Python `python`: PEP 793 adds `PyModExport_` in Python 3.15.
fn hooks(python: PythonVersion) -> &'static [&'static str] {
    if python >= PythonVersion::from((3, 15)) {
        &["PyModExport_", "PyInit_"]
    } else {
        &["PyInit_"]
    }
}

// Report whether the DLL `name`, in lowercase, is a `CPython` build's, as
// delvewheel's `python[0-9]+t?(_d)?\.dll` matches it.
fn is_python(name: &str) -> bool {
    let Some(rest) = name
        .strip_prefix("python")
        .and_then(|rest| rest.strip_suffix(".dll"))
    else {
        return false;
    };
    let rest = rest.strip_suffix("_d").unwrap_or(rest);
    let rest = rest.strip_suffix('t').unwrap_or(rest);
    !rest.is_empty() && rest.bytes().all(|byte| byte.is_ascii_digit())
}

// Report whether a vendored list, one name per line after its comments,
// holds `name`.
fn listed(list: &str, name: &str) -> bool {
    list.lines()
        .any(|line| !line.starts_with('#') && line == name)
}

fn needs(name: &str, missing: &str) -> String {
    format!(
        "`{name}`, a compiled extension module that needs `{missing}`, which this Python \
         release does not provide"
    )
}

fn read(path: &Path) -> Result<Vec<u8>> {
    disk::read(path)?.with_context(|| format!("cannot read {}", path.display()))
}

fn parse<'data>(path: &Path, data: &'data [u8]) -> Result<File<'data>> {
    File::parse(data).with_context(|| format!("cannot read {} as a shared library", path.display()))
}

fn exported(path: &Path, file: &File) -> Result<HashSet<String>> {
    let mut names = HashSet::new();
    for export in file
        .exports()
        .with_context(|| format!("cannot read {}", path.display()))?
    {
        if let NameOrOrdinal::Name(name) = export?.name() {
            names.insert(String::from_utf8_lossy(name).into_owned());
        }
    }
    Ok(names)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

#[cfg(test)]
mod tests;
