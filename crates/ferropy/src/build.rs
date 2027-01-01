//! Compile Python into executables, Rust library crates, `CPython` extensions
//! or standalone C ABI libraries.
//!
//! Generated Cargo packages live beside the entry module: `.ferropy/<name>/` for an
//! executable, with `src/main.rs`; `.ferropy/<name>.lib/`,
//! `.ferropy/<name>.python/` or `.ferropy/<name>.c-abi/` for the corresponding
//! library target, with `src/lib.rs`.
//! Cargo runs in that package directory, so the project's Cargo configuration
//! applies. Builds share intermediate artifacts in `CARGO_TARGET_DIR` or
//! ferropy's cache directory. Shared-library outputs stay inside each package
//! so equal module names do not overwrite another package's linker inputs.
//!
//! Builds of one program share its build directory, so each holds a lock on
//! it from the first write until the result is copied to its destination.
//! Builds of different programs run in parallel.
//!
//! ferropy writes the embedded runtime crate to
//! `ferropy/runtime-<version>-<hash>/` in the target directory, which every
//! program depends on by path.
//!
//! Unless [`Options::strict`] is set, an executable the strict gate rejects runs
//! in an embedded `CPython` interpreter. Its binary is a prebuilt host with
//! the program's sources in a section. The functions that ty proves and the
//! native emitter supports run as native code on the interpreter's objects:
//! their crate, in the build directory, links the host and is compiled
//! instead.

mod artifact;
mod c_abi;
// The binaries resolve the same directory. Only `ferropy clean` reads the
// layout of their entries.
#[expect(dead_code, reason = "builds use only the cache directory")]
#[path = "../host/src/cache.rs"]
mod cache;
mod cargo;
mod embedded;
mod fallback;
mod lock;
mod package;
mod python;
mod replace;
mod resources;

pub use artifact::{Artifact, remove_abandoned_executables};
pub use resources::DataInclude;

use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use clap::ValueEnum;
use ruff_db::system::{SystemPath, SystemPathBuf};

use crate::{
    Release,
    codegen::{self, Crate},
    cpython::{self, Mixed},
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

/// How a program runs when it falls back to `CPython`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, ValueEnum)]
pub enum Backend {
    /// The functions the native emitter supports run natively, the rest
    /// from source.
    #[default]
    Auto,
    /// The whole program runs from source.
    Source,
}

/// Settings for [`build`].
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// The Python release to follow, or `None` to infer it as
    /// [`codegen::emit_rust`] does. Only a program that falls back runs on
    /// a free-threaded build; a native binary follows the release alone.
    pub python: Option<Release>,
    /// How a rejected program's diagnostics are rendered.
    pub format: OutputFormat,
    /// The Cargo profile the program is built with.
    pub profile: Profile,
    /// Fail if the strict gate rejects the program instead of embedding
    /// `CPython`. A library never falls back.
    pub strict: bool,
    /// Modules a program that falls back imports in ways the build cannot
    /// follow, such as through `importlib.import_module`, which it bundles
    /// with the modules they import.
    pub include: Vec<String>,
    /// Files or directories mapped into a fallback program's directory tree.
    pub data: Vec<DataInclude>,
    /// Built wheels whose non-Python package resources the fallback bundles.
    pub data_wheels: Vec<PathBuf>,
    /// How a program that falls back runs.
    pub backend: Backend,
}

/// The artifact generated from a Python program.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Target {
    /// An executable that runs its entry module as `__main__`.
    #[default]
    Binary,
    /// A crate that Rust callers use as a path dependency.
    RustLibrary,
    /// An extension imported by the target `CPython` interpreter.
    PythonExtension,
    /// A standalone native C ABI shared library with a generated C header.
    CAbi,
}

impl Target {
    fn crate_kind(self) -> Crate {
        match self {
            Self::Binary => Crate::Binary,
            Self::RustLibrary | Self::PythonExtension => Crate::Library,
            Self::CAbi => Crate::CLibrary,
        }
    }
}

/// A program to build: a Python file, or a package directory that runs as
/// its `__main__.py`.
#[derive(Debug)]
pub struct Program {
    input: SystemPathBuf,
    entry: SystemPathBuf,
    name: String,
    build_dir: PathBuf,
    target: Target,
}

impl Program {
    /// Resolve the program at `input`, built as `target`. A file is named
    /// after its stem, and a package after its directory. A Python extension
    /// built from a package's `__init__.py` takes the package's name.
    ///
    /// # Errors
    ///
    /// Returns an error if `input` has no name, its name is not UTF-8, or a
    /// directory cannot be resolved. A library must be a file named like a
    /// Python module.
    pub fn resolve(input: &SystemPath, target: Target) -> Result<Self> {
        if target != Target::Binary && input.as_std_path().is_dir() {
            bail!("a library is one module: pass a Python file instead of the directory {input}");
        }
        let (entry, name, parent): (SystemPathBuf, String, PathBuf) =
            if input.as_std_path().is_dir() {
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
                (
                    input.join("__main__.py"),
                    name,
                    input.as_std_path().to_path_buf(),
                )
            } else if target == Target::PythonExtension && input.file_stem() == Some("__init__") {
                // A package's `__init__.py` builds the package, named after its
                // directory, with its build directory beside the package.
                let directory = input
                    .parent()
                    .filter(|dir| !dir.as_str().is_empty())
                    .unwrap_or(SystemPath::new("."));
                let directory = if directory
                    .file_name()
                    .is_some_and(|name| !matches!(name, "." | ".."))
                {
                    directory.as_std_path().to_path_buf()
                } else {
                    dunce::canonicalize(directory.as_std_path())
                        .with_context(|| format!("cannot resolve {directory}"))?
                };
                let name = directory
                    .file_name()
                    .and_then(|name| name.to_str())
                    .with_context(|| format!("{} has no UTF-8 name", directory.display()))?
                    .to_owned();
                let parent = directory.parent().unwrap_or(Path::new("")).to_path_buf();
                (input.to_path_buf(), name, parent)
            } else {
                let name = input.file_stem().unwrap_or_default().to_owned();
                let parent = input
                    .parent()
                    .map_or(Path::new(""), SystemPath::as_std_path)
                    .to_path_buf();
                (input.to_path_buf(), name, parent)
            };
        if name.is_empty() {
            bail!("{input} has no name");
        }
        let build_dir = match target {
            Target::Binary => parent.join(".ferropy").join(&name),
            Target::RustLibrary => parent.join(".ferropy").join(format!("{name}.lib")),
            Target::PythonExtension => parent.join(".ferropy").join(format!("{name}.python")),
            Target::CAbi => parent.join(".ferropy").join(format!("{name}.c-abi")),
        };
        Ok(Self {
            input: input.to_path_buf(),
            entry,
            name,
            build_dir,
            target,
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

/// Check the program and write its Cargo package to its target's build directory
/// without compiling it. Nothing is written if the program is rejected.
///
/// The package is the one [`build`] compiles, so this waits for a build of
/// the same program to finish rather than rewrite its sources mid-compile.
///
/// # Errors
///
/// Returns a [`Rejection`] if the program does not pass the strict gate, and
/// the errors of [`codegen::emit_rust`]. With [`Options::include`], the
/// rejection covers the modules that a fallback build compiles, and the
/// errors that stop such a build before it compiles are returned instead.
/// Returns an error if the package or the runtime crate cannot be written.
pub fn emit(program: &Program, options: &Options) -> Result<()> {
    if program.target == Target::CAbi {
        return c_abi::emit(program, options);
    }
    if program.target == Target::PythonExtension {
        return python::emit(program, options);
    }
    match package(program, options) {
        Err(error) if !options.include.is_empty() && error.is::<Rejection>() => {
            let request = request(
                &program.entry,
                options.python,
                options.format,
                &options.include,
            );
            Err(codegen::explain(&request, &fallback::compilable)?.into())
        }
        result => result.map(|_| ()),
    }
}

fn package(program: &Program, options: &Options) -> Result<(PathBuf, File)> {
    let code = codegen::emit_rust(
        &program.entry,
        options.python,
        options.format,
        program.target.crate_kind(),
    )?;
    let target = cargo::target_dir()?;
    let parent = target.join("ferropy");
    fs::create_dir_all(&parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let runtime = embedded::RUNTIME.install(&parent)?;
    let lock = lock::acquire(&program.build_dir, &program.name)?;
    package::write(
        &program.build_dir,
        &program.name,
        &code,
        &runtime,
        program.target.crate_kind(),
    )?;
    Ok((target, lock))
}

/// Write the sources that a fallback build for `release` writes to the
/// native crate of the program whose entry file is `entry`, without building
/// it: `main.rs`, which runs the program through `ferropy_host::main`, and
/// the `references` and `sites` directories it includes. `interpreter`, a
/// `CPython` of `release`, compiles the references.
///
/// The program is loaded and checked as a fallback build without
/// [`Options::include`] loads and checks it.
///
/// # Errors
///
/// Returns a [`Rejection`] if a module imports a package that a fallback
/// build cannot serve. Returns an error if the program cannot be loaded, if
/// `release` is free-threaded, where a fallback build runs every function
/// from source, if the strict gate accepts the program or no function runs
/// natively, if `interpreter` cannot run or is not `release`, or if the files
/// cannot be written.
pub fn emit_mixed(
    entry: &SystemPath,
    release: Release,
    interpreter: &Path,
    dir: &Path,
) -> Result<()> {
    if release.free_threaded {
        bail!("a fallback build for {release} runs every function from source");
    }
    let sources = codegen::sources(
        &request(entry, Some(release), OutputFormat::Concise, &[]),
        Some(&|_, modules| fallback::references::compilable(interpreter, modules)),
    )?;
    let mixed = sources
        .native
        .with_context(|| format!("no function of {entry} runs natively in a fallback build"))?;
    let compiled =
        fallback::references::compile(interpreter, release, &mixed.modules, &mixed.references)?;
    package::write_native(dir, &mixed.code, &compiled.codes, &compiled.sites)
}

/// Check the program, write its Cargo package and build its target artifact.
///
/// Returns an artifact that owns the binary's temporary directory when `output`
/// is absent. Keep the artifact alive while using its path. An explicit `output`
/// receives a persistent copy. An existing directory as `output`
/// receives the binary under the program's name, as with `cp`. A binary that
/// loads `CPython`'s shared libraries, as on Windows, gets them beside it. A
/// Rust library returns its package directory, which Rust projects depend on by
/// path. Extension and C ABI targets return the shared-library path; a C ABI
/// library gets its header and Windows import library beside it. A strict build
/// writes nothing if the gate rejects the program.
///
/// The build directory stays locked until the binary and its libraries reach
/// their destination. Executables without `output` use a private copy, which
/// later builds cannot replace and dropping the artifact removes.
///
/// # Errors
///
/// A library or strict build returns a [`Rejection`] on gate failure. Other
/// builds may fail to download, link or bundle the interpreter. Returns
/// an error if `output` is the input itself, is given for a Rust library, is in a
/// missing directory, or would have a library replace the input or itself.
/// Returns an error if `cargo` cannot be run, the build fails, or the
/// binary cannot be copied to `output`.
pub fn build(program: &Program, output: Option<&Path>, options: &Options) -> Result<Artifact> {
    if program.target == Target::CAbi {
        return c_abi::build(program, output, options).map(Artifact::persistent);
    }
    if program.target == Target::PythonExtension {
        return python::build(program, output, options).map(Artifact::persistent);
    }
    if program.target == Target::RustLibrary {
        if output.is_some() {
            bail!("a library is its package directory, so -o does not apply");
        }
        let (target, _lock) = package(program, options)?;
        cargo::build(&program.build_dir, &target, options.profile, &[])?;
        return Ok(Artifact::persistent(program.build_dir.clone()));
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
    resources::check(&options.data, &options.data_wheels)?;
    let (executable, libraries, _lock) = match package(program, options) {
        Ok((target, lock)) => (
            cargo::build(&program.build_dir, &target, options.profile, &[])?
                .context("Cargo did not report the program's executable")?,
            Vec::new(),
            lock,
        ),
        // The strict report would bury the error that stops the fallback,
        // so only `ferropy check` shows it.
        Err(error) if !options.strict && error.is::<Rejection>() => fall_back(program, options)?,
        Err(error) => return Err(error),
    };
    let Some((_, output)) = output else {
        return Artifact::temporary(&executable, &libraries).with_context(|| {
            format!("cannot preserve the built program {}", executable.display())
        });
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
    replace::copy(&executable, &output).with_context(|| {
        format!(
            "cannot copy {} to {}",
            executable.display(),
            output.display()
        )
    })?;
    Ok(Artifact::persistent(output))
}

fn request<'a>(
    path: &'a SystemPath,
    python: Option<Release>,
    format: OutputFormat,
    include: &'a [String],
) -> codegen::Request<'a> {
    codegen::Request {
        path,
        python,
        format,
        missing: fallback::MISSING,
        include,
        target: &fallback::target,
        stdlib: &fallback::stdlib,
        decode: &fallback::decode,
    }
}

fn fall_back(program: &Program, options: &Options) -> Result<(PathBuf, Vec<PathBuf>, File)> {
    let sources = codegen::sources(
        &request(
            &program.entry,
            options.python,
            options.format,
            &options.include,
        ),
        (options.backend == Backend::Auto).then_some(&fallback::compilable),
    )?;
    let resources = resources::collect(&sources, &options.data, &options.data_wheels)?;
    let lock = lock::acquire(&program.build_dir, &program.name)?;
    let executable = program
        .build_dir
        .join(format!("{}{}", program.name, env::consts::EXE_SUFFIX));
    let native = sources.native.as_ref().map(|mixed| fallback::Native {
        dir: &program.build_dir,
        name: &program.name,
        code: &mixed.code,
        modules: &mixed.modules,
        references: &mixed.references,
    });
    let libraries = fallback::build(
        &sources,
        &cargo::target_dir()?,
        &executable,
        native.as_ref(),
        &resources,
    )?;
    let release = options
        .python
        .map_or_default(|python| format!(" --python-version {python}"));
    let includes: String = options
        .include
        .iter()
        .flat_map(|name| [" --include ", name])
        .collect();
    let input = program.input.as_str();
    let argument = shlex::try_quote(input).unwrap_or(input.into());
    let units = sources
        .native
        .as_ref()
        .map_or((sources.units, sources.units), Mixed::run_from_source);
    let how = match units {
        (source, total) if source == total => format!("all {total} of its {total} units"),
        (source, total) => format!("{source} of its {total} units"),
    };
    eprintln!(
        "warning: the strict gate rejected {input}, so {how} run from source in the embedded \
         CPython interpreter; run \
         `ferropy check{release}{includes} {argument}` for the reasons. Pass `--strict` to fail instead"
    );
    for warning in &sources.warnings {
        eprintln!("warning: {warning}");
    }
    if let Some(reason) = cpython::source_only_target(sources.python)
        && sources.marked > 0
    {
        let functions = if sources.marked == 1 {
            "1 function that `@ferropy.native` marks runs".to_owned()
        } else {
            format!(
                "{} functions that `@ferropy.native` marks run",
                sources.marked
            )
        };
        eprintln!("warning: {functions} from source, because {reason} runs from source");
    }
    Ok((executable, libraries, lock))
}

fn replaces_input(program: &Program, output: &Path) -> bool {
    dunce::canonicalize(output).is_ok_and(|output| {
        [&program.input, &program.entry].into_iter().any(|input| {
            dunce::canonicalize(input.as_std_path()).is_ok_and(|input| input == output)
        })
    })
}

// Return a library destination in `dir` that is one of the `kept` paths.
// Libraries exist only on Windows, whose file system ignores case.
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
    libraries.iter().find_map(|library| {
        let destination = dir.join(library);
        let destination_key = key(&destination);
        kept.iter()
            .find(|(key, _)| *key == destination_key)
            .map(|(_, path)| (destination, path.to_path_buf()))
    })
}

#[cfg(test)]
mod tests;
