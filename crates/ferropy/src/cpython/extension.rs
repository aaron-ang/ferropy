mod generate;
mod source;

use anyhow::{Context, Result};
use ruff_db::{source as db_source, system::SystemPath};
use ruff_python_stdlib::identifiers;
use ruff_text_size::TextRange;

use super::{Module, Reference, functions};
use crate::{
    Release, analysis, codegen,
    diagnostics::{OutputFormat, Report},
    program::Program,
    syntax::Unsupported,
};

pub(crate) struct Extension {
    pub(crate) code: String,
    pub(crate) modules: Vec<Module>,
    pub(crate) references: Vec<Reference>,
    pub(crate) python: Release,
}

pub(crate) fn emit(
    path: &SystemPath,
    name: &str,
    requested: Option<Release>,
    format: OutputFormat,
) -> Result<Extension> {
    let absolute = analysis::absolute(path)?;
    // A package's `__init__.py` is resolved against the directory that holds
    // the package, so that its imports find the package's submodules.
    let root = if absolute.file_stem() == Some("__init__") {
        absolute.parent().and_then(|dir| dir.parent())
    } else {
        absolute.parent()
    }
    .context("the extension module has no source directory")?;
    let (db, file) = analysis::open_in(
        &absolute,
        root,
        requested.map(|python| python.version),
        analysis::Purpose::Emit,
    )?;
    let entry = file
        .path(&db)
        .as_system_path()
        .context("the extension module is not on disk")?
        .to_path_buf();
    let python = Release {
        version: db.program().python_version(&db),
        free_threaded: codegen::free_threaded(requested, &entry, db.program().python_version(&db))?,
    };
    let program = Program::load(&db, file, &entry, name, Some(root));
    let mut report = Report::from_ty_all(program.modules.iter().map(|module| &module.model));
    let reject = |report: &mut Report, range, construct: String| {
        report.add(
            file,
            range,
            "unsupported-syntax",
            Unsupported::new(construct, false).message(),
        );
    };
    if python.free_threaded {
        reject(
            &mut report,
            TextRange::default(),
            "a native extension for free-threaded Python".to_owned(),
        );
    }
    if !name.is_ascii()
        || !identifiers::is_identifier(name)
        || matches!(name, "__main__" | "__init__")
    {
        reject(
            &mut report,
            TextRange::default(),
            format!("the native extension module name `{name}`"),
        );
    }
    source::validate(&program, &mut report);
    if program
        .modules
        .iter()
        .any(|module| !module.parsed.has_valid_syntax())
    {
        report
            .check()
            .map_err(|report| report.render(&db, file, path, format))?;
        anyhow::bail!("internal error: invalid syntax has no diagnostic");
    }
    let (emitted, dynamic, blocked) = functions(&program)?;
    for (module, range) in dynamic {
        report.add(
            program.modules[module].model.file(),
            range,
            "unsupported-type",
            Unsupported::new("a value without a proven type", false).message(),
        );
    }
    for (module, range, construct) in blocked {
        report.add(
            program.modules[module].model.file(),
            range,
            "unsupported-syntax",
            Unsupported::new(construct, false).message(),
        );
    }
    report
        .check()
        .map_err(|report| report.render(&db, file, path, format))?;
    let (code, references) = generate::emit(&program, emitted)?;
    let code_source = db_source::source_text(&db, file).to_string();
    Ok(Extension {
        code,
        modules: vec![Module {
            path: entry,
            source: code_source,
        }],
        references,
        python,
    })
}
