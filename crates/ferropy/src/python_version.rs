//! Resolve the Python release a program targets, following ty's lookup order.

use std::fs;
use std::ops::RangeInclusive;
use std::str::FromStr;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use pep440_rs::{Operator, VersionSpecifiers};
use ruff_db::system::{OsSystem, SystemPath};
use ruff_python_ast::PythonVersion;
use ruff_python_ast::script::ScriptTag;
use toml::{Table, Value};
use ty_python_semantic::{
    PythonEnvironment, PythonVersionFileSource, PythonVersionSource, PythonVersionWithSource,
};

// Python releases whose semantics generated programs can follow. These are
// the CPython releases still maintained upstream, and CI compares generated
// programs with each of them. Type inspection accepts any release ty does.
const SUPPORTED: RangeInclusive<PythonVersion> = PythonVersion::PY311..=PythonVersion::PY315;

/// A resolved release and a description of where it came from.
pub(crate) struct Target {
    pub(crate) python: PythonVersionWithSource,
    origin: String,
}

impl Target {
    /// Require a release whose semantics generated programs can follow.
    pub(crate) fn supported(self) -> Result<PythonVersionWithSource> {
        if !SUPPORTED.contains(&self.python.version) {
            bail!(
                "Python {} from {} is unsupported; ferropy supports {} to {}. \
                 Pass --python-version to choose a supported release.",
                self.python.version,
                self.origin,
                SUPPORTED.start(),
                SUPPORTED.end()
            );
        }
        Ok(self.python)
    }
}

// Use the first of `requested`, the script's inline `requires-python`, the
// nearest `ty.toml` or `pyproject.toml`, the discovered Python environment and
// ty's default. Project files supply `python-version` before the lower bound
// of `requires-python`.
pub(crate) fn resolve(path: &SystemPath, requested: Option<PythonVersion>) -> Result<Target> {
    let (python, origin) = match requested {
        Some(version) => (
            PythonVersionWithSource {
                version,
                source: PythonVersionSource::Cli,
            },
            "--python-version".to_owned(),
        ),
        None => infer(path)?,
    };
    Ok(Target { python, origin })
}

fn infer(path: &SystemPath) -> Result<(PythonVersionWithSource, String)> {
    let source = fs::read_to_string(path).with_context(|| format!("Cannot open {path}"))?;
    if let Some(tag) = ScriptTag::parse(&source) {
        let metadata = parse_toml(tag.metadata(), path)?;
        if let Some(version) = requires_python(&metadata, path)? {
            return Ok((
                from_file(version, path),
                format!("requires-python in {path}"),
            ));
        }
    }

    let directory = path
        .parent()
        .context("Python file must have a parent directory")?;
    let project = directory.ancestors().find(|ancestor| {
        ["ty.toml", "pyproject.toml"]
            .iter()
            .any(|name| ancestor.join(name).as_std_path().is_file())
    });
    if let Some(root) = project
        && let Some(found) = project_version(root)?
    {
        return Ok(found);
    }

    let system = OsSystem::new(directory);
    let environment = PythonEnvironment::discover(Some(project.unwrap_or(directory)), &system)
        .context("Cannot discover the Python environment")?;
    if let Some(environment) = environment {
        let origin = format!("the Python environment at {}", &**environment.sys_prefix());
        if let Some(version) = environment.python_version_from_metadata() {
            return Ok((version.clone(), origin));
        }
        if let Some(version) = environment
            .site_packages_paths(&system)
            .ok()
            .and_then(|paths| paths.python_version_from_layout())
        {
            return Ok((version, origin));
        }
    }
    Ok((
        PythonVersionWithSource::default(),
        "ty's default".to_owned(),
    ))
}

// `ty.toml` replaces `[tool.ty]` in `pyproject.toml`, but `requires-python`
// still applies when neither sets `python-version`.
fn project_version(root: &SystemPath) -> Result<Option<(PythonVersionWithSource, String)>> {
    let ty_toml = root.join("ty.toml");
    let pyproject = root.join("pyproject.toml");
    let ty_config = read_toml(&ty_toml)?;
    let project = read_toml(&pyproject)?;

    let configured = match &ty_config {
        Some(config) => config
            .get("environment")
            .map(|environment| (environment, &ty_toml)),
        None => project
            .as_ref()
            .and_then(|project| project.get("tool")?.get("ty")?.get("environment"))
            .map(|environment| (environment, &pyproject)),
    };
    if let Some((environment, file)) = configured
        && let Some(version) = environment.get("python-version")
    {
        let text = version
            .as_str()
            .ok_or_else(|| anyhow!("python-version in {file} must be a string"))?;
        let version = PythonVersion::from_str(text)
            .map_err(|error| anyhow!("Invalid python-version in {file}: {error}"))?;
        return Ok(Some((
            from_file(version, file),
            format!("python-version in {file}"),
        )));
    }

    if let Some(project) = &project
        && let Some(table) = project.get("project").and_then(Value::as_table)
        && let Some(version) = requires_python(table, &pyproject)?
    {
        return Ok(Some((
            from_file(version, &pyproject),
            format!("requires-python in {pyproject}"),
        )));
    }
    Ok(None)
}

fn read_toml(path: &SystemPath) -> Result<Option<Table>> {
    if !path.as_std_path().is_file() {
        return Ok(None);
    }
    let text = fs::read_to_string(path).with_context(|| format!("Cannot read {path}"))?;
    parse_toml(&text, path).map(Some)
}

fn parse_toml(text: &str, path: &SystemPath) -> Result<Table> {
    text.parse::<Table>()
        .with_context(|| format!("Invalid TOML in {path}"))
}

// Target the lowest release the specifiers admit, as ty does.
fn requires_python(table: &Table, path: &SystemPath) -> Result<Option<PythonVersion>> {
    let Some(value) = table.get("requires-python") else {
        return Ok(None);
    };
    let text = value
        .as_str()
        .ok_or_else(|| anyhow!("requires-python in {path} must be a string"))?;
    let specifiers = VersionSpecifiers::from_str(text)
        .with_context(|| format!("Invalid requires-python in {path}"))?;
    let lower = specifiers
        .iter()
        .filter(|specifier| {
            matches!(
                specifier.operator(),
                Operator::Equal
                    | Operator::EqualStar
                    | Operator::ExactEqual
                    | Operator::TildeEqual
                    | Operator::GreaterThan
                    | Operator::GreaterThanEqual
            )
        })
        .filter_map(|specifier| {
            let release = specifier.version().release();
            let major = u8::try_from(*release.first()?).ok()?;
            let minor = u8::try_from(release.get(1).copied().unwrap_or(0)).ok()?;
            Some(PythonVersion::from((major, minor)))
        })
        .max();
    lower
        .map(Some)
        .with_context(|| format!("requires-python in {path} has no lower bound"))
}

fn from_file(version: PythonVersion, path: &SystemPath) -> PythonVersionWithSource {
    PythonVersionWithSource {
        version,
        source: PythonVersionSource::ConfigFile(PythonVersionFileSource::new(
            Arc::new(path.to_path_buf()),
            None,
        )),
    }
}
