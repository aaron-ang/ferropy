mod interpreter;

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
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
    let prepared = prepare(program, options)?;
    let output = match output {
        Some(dir) if dir.is_dir() => dir.join(format!("{}{}", program.name, prepared.suffix)),
        Some(path) => path.to_owned(),
        None => PathBuf::from(format!("{}{}", program.name, prepared.suffix)),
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
    replace::copy(&library.library, &output)
        .with_context(|| format!("cannot write the extension {}", output.display()))?;
    Ok(output)
}

fn prepare(program: &Program, options: &Options) -> Result<Prepared> {
    let extension = extension::emit(&program.entry, options.python, options.format)?;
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
