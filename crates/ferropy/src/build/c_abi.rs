mod header;

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use super::{Backend, Options, Program, cargo, embedded, lock, replace};
use crate::analysis::{self, Purpose};
use crate::codegen;
use crate::program::Program as PythonProgram;

pub(super) fn emit(program: &Program, options: &Options) -> Result<()> {
    package(program, options).map(|_| ())
}

pub(super) fn build(
    program: &Program,
    output: Option<&Path>,
    options: &Options,
) -> Result<PathBuf> {
    let (target, _lock) = package(program, options)?;
    let artifact = cargo::shared_library(&program.build_dir, &target, options.profile, &[])?;
    let name = artifact
        .library
        .file_name()
        .context("Cargo's shared library has no file name")?;
    let output = match output {
        Some(directory) if directory.is_dir() => directory.join(name),
        Some(path) => path.to_owned(),
        None => Path::new(".").join(name),
    };
    let directory = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    if !directory.is_dir() {
        bail!("the directory {} does not exist", directory.display());
    }
    if output.file_name() != Some(name) {
        bail!(
            "the shared library must keep the name {} so native linkers can find it; \
             choose an output directory with -o",
            name.to_string_lossy()
        );
    }
    if super::replaces_input(program, &output) {
        bail!(
            "the shared library {} would replace the input; choose another path with -o",
            output.display()
        );
    }
    let header = program.build_dir.join(format!("{}.h", program.name));
    let mut companions = vec![header];
    companions.extend(artifact.import_library.iter().cloned());
    let names: Vec<_> = companions
        .iter()
        .map(|path| {
            path.file_name()
                .map(PathBuf::from)
                .context("a shared library companion has no file name")
        })
        .collect::<Result<_>>()?;
    if let Some((destination, kept)) = super::collision(
        &[
            program.input.as_std_path(),
            program.entry.as_std_path(),
            &output,
        ],
        directory,
        &names,
    ) {
        bail!(
            "the companion {} would replace {}; choose another directory with -o",
            destination.display(),
            kept.display()
        );
    }
    for (source, name) in companions.iter().zip(names) {
        replace::copy(source, &directory.join(name))
            .with_context(|| format!("cannot copy {}", source.display()))?;
    }
    replace::copy(&artifact.library, &output)
        .with_context(|| format!("cannot copy the shared library to {}", output.display()))?;
    Ok(output)
}

fn package(program: &Program, options: &Options) -> Result<(PathBuf, File)> {
    if options.backend == Backend::Source {
        bail!("the C ABI target requires native compilation; --backend source is unavailable");
    }
    let python = options.python.map(|release| release.version);
    let (db, file) = analysis::open(&program.entry, python, Purpose::Emit)?;
    let module = PythonProgram::load(&db, file, &program.entry, &program.name, None);
    let code = codegen::c_abi::emit(&module, &db, &program.entry, options.format)?;
    let target = cargo::target_dir()?;
    let parent = target.join("ferropy");
    fs::create_dir_all(&parent).with_context(|| format!("cannot create {}", parent.display()))?;
    let runtime = embedded::RUNTIME.install(&parent)?;
    let lock = lock::acquire(&program.build_dir, &program.name)?;
    super::package::write_c_abi(&program.build_dir, &program.name, &code, &runtime)?;
    let source = program.build_dir.join("src/lib.rs");
    let header = header::generate(&source, &program.name)?;
    super::package::write_if_changed(
        &program.build_dir.join(format!("{}.h", program.name)),
        header,
    )?;
    Ok((target, lock))
}
