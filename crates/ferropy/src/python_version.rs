//! Resolve the Python release a program targets, following ty's lookup order.

use std::fmt::{self, Display, Formatter};
use std::fs;
use std::str::FromStr;
use std::sync::Arc;

use anyhow::{Context, Result, anyhow, bail};
use pep440_rs::{Operator, VersionSpecifiers};
use pep508_rs::PackageName;
use ruff_db::system::{OsSystem, SystemPath, SystemPathBuf};
use ruff_python_ast::PythonVersion;
use ruff_python_ast::script::ScriptTag;
use toml::{Table, Value};

use crate::config::{FREE_THREADED_PYTHON_VERSIONS, PYTHON_VERSIONS};
use ty_python_semantic::{
    PythonEnvironment, PythonVersionFileSource, PythonVersionSource, PythonVersionWithSource,
    SitePackagesPaths,
};

/// A Python release and whether it is `CPython`'s free-threaded build (PEP
/// 703), spelled as uv and `CPython` spell it: `3.14`, or `3.14t` for the
/// free-threaded build.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Release {
    /// The release.
    pub version: PythonVersion,
    /// Whether the build runs without the global interpreter lock.
    pub free_threaded: bool,
}

impl From<PythonVersion> for Release {
    fn from(version: PythonVersion) -> Self {
        Self {
            version,
            free_threaded: false,
        }
    }
}

impl FromStr for Release {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (version, free_threaded) = match text.strip_suffix('t') {
            Some(version) => (version, true),
            None => (text, false),
        };
        let version = PythonVersion::from_str(version).map_err(|error| error.to_string())?;
        if free_threaded {
            Self::free_threaded(version)
        } else {
            Ok(Self {
                version,
                free_threaded,
            })
        }
    }
}

impl Release {
    /// The free-threaded build of `version`.
    ///
    /// # Errors
    ///
    /// Returns an error if `version` has no free-threaded build, or one older
    /// than ferropy supports.
    pub fn free_threaded(version: PythonVersion) -> Result<Self, String> {
        if !version.free_threaded_build_available() {
            return Err(format!("Python {version} has no free-threaded build"));
        }
        if !FREE_THREADED_PYTHON_VERSIONS.contains(&version) {
            if let Some(first) = FREE_THREADED_PYTHON_VERSIONS.first()
                && version < *first
            {
                return Err(format!(
                    "ferropy supports free-threaded builds from Python {first}, not {version}"
                ));
            }
            let supported = FREE_THREADED_PYTHON_VERSIONS
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(format!(
                "ferropy supports free-threaded builds for Python {supported}, not {version}"
            ));
        }
        Ok(Self {
            version,
            free_threaded: true,
        })
    }
}

impl Display for Release {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let suffix = if self.free_threaded { "t" } else { "" };
        write!(f, "{}{suffix}", self.version)
    }
}

/// A resolved release and a description of where it came from.
pub(crate) struct Target {
    pub(crate) python: PythonVersionWithSource,
    origin: String,
}

impl Target {
    /// Require a release whose semantics generated programs can follow.
    pub(crate) fn supported(self) -> Result<PythonVersionWithSource> {
        if !PYTHON_VERSIONS.contains(&self.python.version) {
            bail!(
                "Python {} from {} is unsupported; ferropy supports {} to {}. \
                 Pass --python-version to choose a supported release.",
                self.python.version,
                self.origin,
                PYTHON_VERSIONS.first().unwrap(),
                PYTHON_VERSIONS.last().unwrap()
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
    if let Some(root) = project(directory)
        && let Some(found) = project_version(root)?
    {
        return Ok(found);
    }

    if let Some(environment) = Environment::discover(path)?
        && let Some(version) = environment.release()
    {
        return Ok((version, environment.origin()));
    }
    Ok((
        PythonVersionWithSource::default(),
        "ty's default".to_owned(),
    ))
}

fn project(directory: &SystemPath) -> Option<&SystemPath> {
    directory.ancestors().find(|ancestor| {
        ["ty.toml", "pyproject.toml"]
            .iter()
            .any(|name| ancestor.join(name).as_std_path().is_file())
    })
}

/// The Python environment ty uses for a program.
pub(crate) struct Environment {
    python: PythonEnvironment,
    system: OsSystem,
}

impl Environment {
    /// Discover the environment for the program at `path`: an activated
    /// one, the project's `.venv`, or the interpreter on `PATH`.
    ///
    /// # Errors
    ///
    /// Returns an error if `path` has no directory or an activated
    /// environment cannot be read.
    pub(crate) fn discover(path: &SystemPath) -> Result<Option<Self>> {
        let directory = path
            .parent()
            .context("Python file must have a parent directory")?;
        let system = OsSystem::new(directory);
        let python =
            PythonEnvironment::discover(Some(project(directory).unwrap_or(directory)), &system)
                .context("Cannot discover the Python environment")?;
        Ok(python.map(|python| Self { python, system }))
    }

    /// The release from `pyvenv.cfg`, or else from the `site-packages` path.
    pub(crate) fn release(&self) -> Option<PythonVersionWithSource> {
        self.python
            .python_version_from_metadata()
            .cloned()
            .or_else(|| self.site_packages().ok()?.python_version_from_layout())
    }

    /// Whether the environment's interpreter is the free-threaded build,
    /// whose `site-packages` lies in `lib/python3.14t`. ty reads the release
    /// from the same directory, where Windows shows neither.
    pub(crate) fn free_threaded(&self) -> bool {
        let layout = self
            .site_packages()
            .ok()
            .and_then(|sites| sites.python_version_from_layout());
        matches!(
            layout.map(|release| release.source),
            Some(PythonVersionSource::InstallationDirectoryLayout {
                site_packages_parent_dir,
                ..
            }) if site_packages_parent_dir.ends_with('t')
        )
    }

    /// The environment's `site-packages` directories.
    ///
    /// # Errors
    ///
    /// Returns an error if the environment cannot be read.
    pub(crate) fn site_packages(&self) -> Result<SitePackagesPaths> {
        self.python
            .site_packages_paths(&self.system)
            .with_context(|| format!("cannot read {}", self.origin()))
    }

    /// A description of the environment for messages.
    pub(crate) fn origin(&self) -> String {
        format!("the Python environment at {}", &**self.python.sys_prefix())
    }

    pub(crate) fn executable(&self) -> Option<SystemPathBuf> {
        let prefix: &SystemPath = self.python.sys_prefix();
        let names = if cfg!(windows) {
            ["Scripts/python.exe", "python.exe"]
        } else {
            ["bin/python3", "bin/python"]
        };
        names
            .into_iter()
            .map(|name| prefix.join(name))
            .find(|path| path.as_std_path().is_file())
    }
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

/// The project that the nearest `pyproject.toml` above the program at `path`
/// names, if any.
///
/// # Errors
///
/// Returns an error if the file cannot be read, or its name is not valid.
pub(crate) fn project_name(path: &SystemPath) -> Result<Option<PackageName>> {
    let Some(pyproject) = path
        .ancestors()
        .skip(1)
        .map(|ancestor| ancestor.join("pyproject.toml"))
        .find(|pyproject| pyproject.as_std_path().is_file())
    else {
        return Ok(None);
    };
    let table = read_toml(&pyproject)?;
    let Some(name) = table
        .as_ref()
        .and_then(|table| table.get("project")?.get("name"))
    else {
        return Ok(None);
    };
    name.as_str()
        .and_then(|name| PackageName::from_str(name).ok())
        .map(Some)
        .with_context(|| format!("project.name in {pyproject} must be a valid package name"))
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

#[cfg(test)]
mod tests;
