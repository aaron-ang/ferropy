//! Build each corpus program with `ferropy build --fallback`, in a virtual
//! environment with the corpus's dependencies, name what stops a build, and
//! compare the binaries with `CPython`.

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use super::{
    check::{self, Rejection},
    compare::{self, Behavior},
};

/// The line ferropy prints between the strict gate's report and the
/// fallback build's own errors.
const FALLBACK: &str = "warning: the strict gate rejected ";

/// A virtual environment with every dependency the corpus declares.
pub(super) struct Environment {
    dir: PathBuf,
    pub(super) python: PathBuf,
    /// The standard library and `site-packages` directories.
    pub(super) libraries: Vec<PathBuf>,
}

impl Environment {
    /// Create the environment at `dir` for the Python release `python` with
    /// the dependencies and dependency groups of `checkout`'s
    /// `pyproject.toml`. `uv pip` installs them because, unlike `uv sync`, it
    /// ignores the corpus's `requires-python`, which can be newer.
    pub(super) fn create(dir: &Path, checkout: &Path, python: &str) -> Result<Self> {
        let path = checkout.join("pyproject.toml");
        let text =
            fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let project: toml::Table =
            toml::from_str(&text).with_context(|| format!("cannot parse {}", path.display()))?;
        let groups: Vec<String> = project
            .get("dependency-groups")
            .and_then(toml::Value::as_table)
            .map_or_default(|groups| groups.keys().cloned().collect());
        eprintln!("Installing the corpus's dependencies for Python {python}");
        // CI's cache restores `target/` directories without their files, and
        // `uv venv --clear` refuses a directory that is not an environment.
        if dir.exists() {
            fs::remove_dir_all(dir).with_context(|| format!("cannot remove {}", dir.display()))?;
        }
        uv(
            checkout,
            Command::new("uv")
                .args(["venv", "--quiet", "--python", python])
                .arg(dir),
        )?;
        uv(
            checkout,
            Command::new("uv")
                .args(["pip", "install", "--quiet", "--python"])
                .arg(dir)
                .args(["--requirements", "pyproject.toml"])
                .args(groups.iter().flat_map(|group| ["--group", group])),
        )?;
        // The layout on Unix. The report does not run on Windows, which
        // would not run binaries named like the programs either.
        let python = dir.join("bin/python");
        let output = Command::new(&python)
            .args([
                "-c",
                "import sysconfig\n\
                 for name in 'stdlib', 'purelib', 'platlib': print(sysconfig.get_path(name))",
            ])
            .output()
            .with_context(|| format!("cannot run {}", python.display()))?;
        if !output.status.success() {
            bail!(
                "{} cannot name its libraries: {}",
                python.display(),
                String::from_utf8_lossy(&output.stderr).trim()
            );
        }
        let mut libraries: Vec<PathBuf> = String::from_utf8(output.stdout)?
            .lines()
            .map(PathBuf::from)
            .collect();
        libraries.dedup();
        Ok(Self {
            dir: dir.to_owned(),
            python,
            libraries,
        })
    }
}

fn uv(checkout: &Path, command: &mut Command) -> Result<()> {
    let output = command
        .current_dir(checkout)
        .output()
        .context("cannot run uv, which installs the corpus's dependencies")?;
    if !output.status.success() {
        bail!(
            "{command:?} failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

/// What `ferropy build --fallback` made of a program.
#[derive(Deserialize, Serialize)]
pub(super) enum Build {
    /// How the binary behaves compared with `CPython`.
    Built(Behavior),
    /// The first error that stopped the build.
    Rejected(Rejection),
    /// ferropy failed without a report, such as on an internal error.
    Failed(String),
}

/// Build the program at `path` in `checkout` for the Python release
/// `python` and compare the binary with `CPython`. The binary, and the
/// cache it unpacks into, go in the build directory, `.ferropy/<name>`,
/// which is removed afterwards: a fallback binary holds the standard
/// library, and the corpus's would not fit on a CI runner. It keeps the
/// program's file name, so both report the same name for themselves.
pub(super) fn build(
    ferropy: &Path,
    checkout: &Path,
    path: &str,
    python: &str,
    environment: &Environment,
) -> Result<Build> {
    let source = Path::new(path);
    let (Some(dir), Some(name), Some(stem)) =
        (source.parent(), source.file_name(), source.file_stem())
    else {
        bail!("{path} is not a file path");
    };
    let package = checkout.join(dir).join(".ferropy").join(stem);
    let binary = package.join(name);
    let output = Command::new(ferropy)
        .current_dir(checkout)
        .env("VIRTUAL_ENV", &environment.dir)
        .args([
            "build",
            "--fallback",
            "--output-format=concise",
            "--python-version",
            python,
            "-o",
        ])
        .arg(&binary)
        .arg(path)
        .output()
        .with_context(|| format!("cannot run {}", ferropy.display()))?;
    let build = if output.status.success() {
        compare::compare(
            &binary,
            &package.join("cache"),
            checkout,
            path,
            python,
            environment,
        )
        .map(Build::Built)
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let errors = errors(&stderr);
        match errors.lines().find_map(check::parse) {
            Some(rejection) if output.status.code() == Some(1) => Ok(Build::Rejected(rejection)),
            _ => Ok(Build::Failed(errors.trim().to_owned())),
        }
    };
    match fs::remove_dir_all(&package) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => {
            Err(error).with_context(|| format!("cannot remove {}", package.display()))
        }
        _ => build,
    }
}

/// The fallback build's own errors, which follow the strict gate's report if
/// ferropy prints it.
fn errors(stderr: &str) -> &str {
    stderr
        .split_once(FALLBACK)
        .map_or(stderr, |(_, errors)| errors)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_first_error_of_the_fallback_build() {
        let fallback = "a.py:3:8: error[unsupported-syntax] importing `numpy`, which needs the \
                        compiled extension module `numpy._core`, in a program that runs in the \
                        embedded interpreter is not supported\n";
        let construct = "importing `…`, which needs the compiled extension module `numpy._core`, \
                         in a program that runs in the embedded interpreter is not supported";
        let strict = "a.py:1:1: error[unsupported-syntax] class definition is not supported yet\n\
                      a.py:1:1: info[fallback] `f` needs the interpreter: it has an error\n\
                      warning: the strict gate rejected a.py, so it runs in the embedded CPython \
                      interpreter\n";
        for stderr in [format!("{strict}{fallback}"), fallback.to_owned()] {
            let rejection = errors(&stderr).lines().find_map(check::parse).unwrap();
            assert_eq!(
                (rejection.code.as_str(), rejection.construct.as_str()),
                ("unsupported-syntax", construct),
                "{stderr}"
            );
        }
    }
}
