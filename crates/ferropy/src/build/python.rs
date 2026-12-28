mod interpreter;

use std::{
    fs::{self, File},
    path::{self, Path, PathBuf},
};

use anyhow::{Context as _, Result, bail};

use super::{Options, Program, cargo, embedded, fallback, lock, package, replace};
use crate::cpython::extension;

struct Prepared {
    target: PathBuf,
    interpreter: PathBuf,
    suffix: String,
    _lock: File,
}

pub(super) fn emit(program: &Program, options: &Options) -> Result<()> {
    prepare(program, options).map(|_| ())
}

pub(super) fn build(
    program: &Program,
    output: Option<&Path>,
    options: &Options,
) -> Result<PathBuf> {
    // CPython imports a compiled package from `__init__<suffix>` in the
    // package's directory.
    let package = program.entry.file_stem() == Some("__init__");
    let prepared = prepare(program, options)?;
    let file = if package {
        Path::new(&program.name).join(format!("__init__{}", prepared.suffix))
    } else {
        PathBuf::from(format!("{}{}", program.name, prepared.suffix))
    };
    let output = match output {
        Some(path) if !path.is_dir() => {
            if package && !path::absolute(path)?.ends_with(&file) {
                bail!(
                    "CPython does not import a package from {}; pass an existing directory that will hold {} with -o",
                    path.display(),
                    program.name
                );
            }
            path.to_owned()
        }
        dir => dir.unwrap_or(Path::new("")).join(file),
    };
    if super::replaces_input(program, &output) {
        bail!(
            "the extension {} would replace the input; choose another path with -o",
            output.display()
        );
    }
    let library = cargo::shared_library(
        &program.build_dir,
        &prepared.target,
        options.profile,
        &[("PYO3_PYTHON", prepared.interpreter.as_os_str())],
    )?;
    drop(library.import_library);
    if let Some(dir) = output.parent().filter(|_| package) {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    replace::copy(&library.library, &output)
        .with_context(|| format!("cannot write the extension {}", output.display()))?;
    Ok(output)
}

fn prepare(program: &Program, options: &Options) -> Result<Prepared> {
    let extension = extension::emit(
        &program.entry,
        &program.name,
        options.python,
        options.format,
    )?;
    let target = cargo::target_dir()?;
    let parent = target.join("ferropy");
    fs::create_dir_all(&parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let cpython = embedded::CPYTHON.install(&parent)?;
    let interpreter = interpreter::discover(&program.entry, extension.python)?;
    let lock = lock::acquire(&program.build_dir, &program.name)?;
    package::write_python(
        &program.build_dir,
        &program.name,
        &extension.code,
        &cpython,
        include_str!("python/build.rs"),
    )?;
    let executable = interpreter
        .executable
        .to_str()
        .context("the target interpreter path is not UTF-8")?;
    package::write_if_changed(
        &program.build_dir.join("src/interpreter.rs"),
        format!("{executable:?}"),
    )?;
    for optimize in 0..3 {
        let compiled = fallback::references::compile_optimized(
            &interpreter.executable,
            extension.python,
            &extension.modules,
            &extension.references,
            optimize,
        )?;
        let dir = program
            .build_dir
            .join("src/sites")
            .join(optimize.to_string());
        fs::create_dir_all(&dir)?;
        for (index, sites) in compiled.sites.iter().enumerate() {
            package::write_if_changed(&dir.join(index.to_string()), sites)?;
        }
        let dir = program
            .build_dir
            .join("src/references")
            .join(optimize.to_string());
        fs::create_dir_all(&dir)?;
        for (index, code) in compiled.codes.iter().enumerate() {
            package::write_if_changed(&dir.join(index.to_string()), code)?;
        }
    }
    let (major, minor, micro, level, serial) = &interpreter.version;
    let version = format!("({major}u8, {minor}u8, {micro}u16, {level:?}, {serial}u16)");
    package::write_if_changed(&program.build_dir.join("src/version.rs"), version)?;
    Ok(Prepared {
        target,
        interpreter: interpreter.executable,
        suffix: interpreter.suffix,
        _lock: lock,
    })
}
