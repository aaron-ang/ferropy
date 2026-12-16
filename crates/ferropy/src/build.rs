//! Compile a Python program into a native binary: check and emit it with
//! [`codegen::emit_rust`], then build the Rust as a Cargo package.
//!
//! Each program's package lives in its build directory, `.ferropy/<name>/`
//! next to the input file or inside the package directory, with `Cargo.toml`
//! and `src/main.rs`. A library's package is `.ferropy/<name>.lib/`, with
//! `src/lib.rs`, so a program built from the same file leaves it alone.
//! Cargo runs in the package directory, so the project's Cargo configuration
//! applies. Programs share one target directory, `CARGO_TARGET_DIR` or
//! ferropy's cache directory, so the runtime is compiled once per profile.
//!
//! ferropy writes the embedded runtime crate to
//! `ferropy/runtime-<version>-<hash>/` in the target directory, which every
//! program depends on by path.
//!
//! With [`Options::fallback`], a program the strict gate rejects runs in an
//! embedded `CPython` interpreter instead. Its binary is a prebuilt host with
//! the program's sources appended, so it compiles no Rust.

mod cargo;
mod embedded;
mod fallback;
mod package;

use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process,
};

use anyhow::{Context, Result, anyhow, bail};
use ruff_db::system::{SystemPath, SystemPathBuf};
use ruff_python_ast::PythonVersion;

use crate::{
    codegen::{self, Crate},
    diagnostics::{OutputFormat, Rejection},
};

/// How a program is compiled.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Profile {
    /// Cargo's `release` profile.
    #[default]
    Release,
    /// Cargo's `dev` profile, unoptimized and faster to build.
    Debug,
}

/// Settings for [`build`].
#[derive(Clone, Copy, Debug, Default)]
pub struct Options {
    /// The Python release to follow, or `None` to infer it as
    /// [`codegen::emit_rust`] does.
    pub python: Option<PythonVersion>,
    /// How a rejected program's diagnostics are rendered.
    pub format: OutputFormat,
    /// The Cargo profile the program is built with.
    pub profile: Profile,
    /// Run a program the strict gate rejects in an embedded `CPython`
    /// interpreter instead of failing. A library never falls back.
    pub fallback: bool,
}

/// A program to build: a Python file, or a package directory that runs as
/// its `__main__.py`.
#[derive(Debug)]
pub struct Program {
    input: SystemPathBuf,
    entry: SystemPathBuf,
    name: String,
    build_dir: PathBuf,
    kind: Crate,
}

impl Program {
    /// Resolve the program at `input`, built as `kind`. A file is named
    /// after its stem, and a package after its directory.
    ///
    /// # Errors
    ///
    /// Returns an error if `input` has no name, its name is not UTF-8, or a
    /// directory cannot be resolved. A library must be a file named like a
    /// Python module.
    pub fn resolve(input: &SystemPath, kind: Crate) -> Result<Self> {
        if kind == Crate::Library && input.as_std_path().is_dir() {
            bail!("a library is one module: pass a Python file instead of the directory {input}");
        }
        let (entry, name, parent) = if input.as_std_path().is_dir() {
            // `.` and `..` name their package only once resolved. Other
            // names stay as given, even through a symbolic link.
            let name = if let Some(name) = input
                .file_name()
                .filter(|name| !matches!(*name, "." | ".."))
            {
                name.to_owned()
            } else {
                let dir = dunce::canonicalize(input.as_std_path())
                    .with_context(|| format!("cannot resolve {input}"))?;
                let name = dir.file_name().unwrap_or_default();
                name.to_str()
                    .with_context(|| format!("{} is not valid UTF-8", dir.display()))?
                    .to_owned()
            };
            (input.join("__main__.py"), name, input.as_std_path())
        } else {
            let name = input.file_stem().unwrap_or_default().to_owned();
            let parent = input
                .parent()
                .map_or(Path::new(""), SystemPath::as_std_path);
            (input.to_path_buf(), name, parent)
        };
        if name.is_empty() {
            bail!("{input} has no name");
        }
        let build_dir = match kind {
            Crate::Binary => parent.join(".ferropy").join(&name),
            Crate::Library => parent.join(".ferropy").join(format!("{name}.lib")),
        };
        Ok(Self {
            input: input.to_path_buf(),
            entry,
            name,
            build_dir,
            kind,
        })
    }

    /// The Python file the program starts in.
    #[must_use]
    pub fn entry(&self) -> &SystemPath {
        &self.entry
    }

    /// The program's name, which its default binary takes.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Check the program and write its Cargo package to `.ferropy/<name>`
/// without compiling it. Nothing is written if the program is rejected.
///
/// # Errors
///
/// Returns a [`Rejection`] if the program does not pass the strict gate, and
/// the errors of [`codegen::emit_rust`]. Returns an error if the package or
/// the runtime crate cannot be written.
pub fn emit(program: &Program, options: Options) -> Result<()> {
    package(program, options).map(|_| ())
}

// Returns the shared target directory.
fn package(program: &Program, options: Options) -> Result<PathBuf> {
    let code = codegen::emit_rust(&program.entry, options.python, options.format, program.kind)?;
    let target = cargo::target_dir()?;
    let parent = target.join("ferropy");
    fs::create_dir_all(&parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let runtime = embedded::RUNTIME.install(&parent)?;
    package::write(
        &program.build_dir,
        &program.name,
        &code,
        &runtime,
        program.kind,
    )?;
    Ok(target)
}

/// Check the program, write its Cargo package to `.ferropy/<name>` and build
/// it.
///
/// Returns the binary: `output` if given, which receives a copy, or else the
/// executable in Cargo's target directory. An existing directory as `output`
/// receives the binary under the program's name, as with `cp`. A binary that
/// loads `CPython`'s shared libraries, as on Windows, gets them beside it. A
/// library returns its package directory, which Rust projects depend on by
/// path. Nothing is written if the program is rejected.
///
/// # Errors
///
/// Returns the errors of [`emit`]. Returns an error if `output` is the input
/// itself, is given for a library, is in a missing directory, or would have a
/// library replace the input or itself. Returns an error if `cargo` cannot be
/// run, the build fails, or the binary cannot be copied to `output`.
pub fn build(program: &Program, output: Option<&Path>, options: Options) -> Result<PathBuf> {
    if program.kind == Crate::Library {
        if output.is_some() {
            bail!("a library is its package directory, so -o does not apply");
        }
        let target = package(program, options)?;
        cargo::build(&program.build_dir, &target, options.profile, &[])?;
        return Ok(program.build_dir.clone());
    }
    let output = output.map(|given| {
        let resolved = if given.is_dir() {
            given.join(format!("{}{}", program.name, env::consts::EXE_SUFFIX))
        } else {
            given.to_owned()
        };
        (given, resolved)
    });
    // A file without an extension, or a package directory, is named like its
    // default binary.
    if let Some((given, resolved)) = &output
        && [*given, resolved.as_path()]
            .into_iter()
            .any(|output| replaces_input(program, output))
    {
        bail!(
            "the binary {} would replace the input; choose another path with -o",
            given.display()
        );
    }
    let (executable, libraries) = match package(program, options) {
        Ok(target) => (
            cargo::build(&program.build_dir, &target, options.profile, &[])?
                .context("Cargo did not report the program's executable")?,
            Vec::new(),
        ),
        Err(error) if options.fallback && error.is::<Rejection>() => {
            eprint!("{error}");
            eprintln!(
                "warning: the strict gate rejected {}, so it runs in the embedded CPython \
                 interpreter",
                program.input
            );
            let sources = codegen::sources(
                &program.entry,
                options.python,
                options.format,
                fallback::MISSING,
            )?;
            fs::create_dir_all(&program.build_dir).with_context(|| {
                format!(
                    "cannot create the build directory {}",
                    program.build_dir.display()
                )
            })?;
            let executable =
                program
                    .build_dir
                    .join(format!("{}{}", program.name, env::consts::EXE_SUFFIX));
            let libraries = fallback::build(&sources, &cargo::target_dir()?, &executable)?;
            (executable, libraries)
        }
        Err(error) => return Err(error),
    };
    let Some((_, output)) = output else {
        return Ok(executable);
    };
    let beside = |path: &Path| path.parent().unwrap_or(Path::new("")).to_owned();
    let dir = beside(&output);
    if !dir.as_os_str().is_empty() && !dir.is_dir() {
        bail!(
            "cannot write {}: the directory {} does not exist",
            output.display(),
            dir.display()
        );
    }
    let kept = [
        program.input.as_std_path(),
        program.entry.as_std_path(),
        &output,
    ];
    if let Some((library, path)) = collision(&kept, &dir, &libraries) {
        bail!(
            "the library {} would replace {}; choose another path with -o",
            library.display(),
            path.display()
        );
    }
    fallback::copy_all(&libraries, &beside(&executable), &dir)?;
    replace(&output, |temporary| {
        fs::copy(&executable, temporary).map(drop)
    })
    .with_context(|| {
        format!(
            "cannot copy {} to {}",
            executable.display(),
            output.display()
        )
    })?;
    Ok(output)
}

fn replaces_input(program: &Program, output: &Path) -> bool {
    dunce::canonicalize(output).is_ok_and(|output| {
        [&program.input, &program.entry].into_iter().any(|input| {
            dunce::canonicalize(input.as_std_path()).is_ok_and(|input| input == output)
        })
    })
}

// Return a library destination in `dir`, or a directory holding one, that is
// one of the `kept` paths. Libraries exist only on Windows, whose file
// system ignores case.
fn collision(kept: &[&Path], dir: &Path, libraries: &[PathBuf]) -> Option<(PathBuf, PathBuf)> {
    let key = |path: &Path| {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let parent = dunce::canonicalize(parent).unwrap_or_else(|_| parent.to_owned());
        let name = path.file_name().unwrap_or_default();
        parent.join(name).to_string_lossy().to_lowercase()
    };
    let kept: Vec<_> = kept.iter().map(|path| (key(path), *path)).collect();
    libraries
        .iter()
        .flat_map(|library| library.ancestors())
        .filter(|library| !library.as_os_str().is_empty())
        .find_map(|library| {
            let destination = dir.join(library);
            let destination_key = key(&destination);
            kept.iter()
                .find(|(key, _)| *key == destination_key)
                .map(|(_, path)| (destination, path.to_path_buf()))
        })
}

// Write `output` as a temporary file beside it, then rename it into place.
// Overwriting the old file in place would fail while it runs and, on macOS,
// would make the kernel kill the new binary for a stale code signature.
fn replace(output: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> Result<()> {
    let name = output.file_name().unwrap_or_default().to_string_lossy();
    let temporary = output.with_file_name(format!(".{name}.{}.tmp", process::id()));
    write(&temporary)
        .map_err(anyhow::Error::from)
        .and_then(|()| fs::rename(&temporary, output).map_err(replacing))
        .inspect_err(|_| {
            fs::remove_file(&temporary).ok();
        })
}

// Windows refuses to replace a file that a running program holds open.
fn replacing(error: io::Error) -> anyhow::Error {
    if cfg!(windows) && error.kind() == io::ErrorKind::PermissionDenied {
        anyhow!("{error}; close the program if it is running")
    } else {
        error.into()
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::collision;

    #[test]
    fn finds_a_library_that_would_replace_a_kept_path() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let libraries = [
            PathBuf::from("python314/_ssl.pyd"),
            PathBuf::from("python314.dll"),
            PathBuf::from("vcruntime140.dll"),
        ];
        let input = dir.join("VCRuntime140.DLL");
        let output = dir.join("app.exe");
        let found = collision(&[&input, &output], dir, &libraries).unwrap();
        assert_eq!(found, (dir.join("vcruntime140.dll"), input));
        let output = dir.join("python314.dll");
        assert_eq!(collision(&[&output], dir, &libraries).unwrap().1, output);
        let output = dir.join("Python314");
        assert_eq!(
            collision(&[&output], dir, &libraries).unwrap().0,
            dir.join("python314")
        );
        let output = dir.join("app.exe");
        assert!(collision(&[&output, Path::new("app.py")], dir, &libraries).is_none());
    }
}
