//! Run Cargo on a program's package and find the binary it builds.

use std::{
    env,
    ffi::OsStr,
    io,
    path::{self, Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, anyhow, bail};
use etcetera::BaseStrategy;
use serde_json::Value;

use super::Profile;

/// Build the package in `dir` into `target` and return its executable, if
/// any.
/// `variables` are set in Cargo's environment.
pub(super) fn build(
    dir: &Path,
    target: &Path,
    profile: Profile,
    variables: &[(&str, &OsStr)],
) -> Result<Option<PathBuf>> {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .current_dir(dir)
        .args(["build", "--message-format=json-render-diagnostics"])
        .env("CARGO_TARGET_DIR", target)
        .envs(variables.iter().copied());
    if profile == Profile::Release {
        cargo.arg("--release");
    }
    let output = cargo
        .stderr(Stdio::inherit())
        .output()
        .map_err(|error| missing_cargo(&cargo, &error))?;
    if !output.status.success() {
        bail!("cargo failed to build {}", dir.display());
    }

    let messages =
        String::from_utf8(output.stdout).context("cannot read Cargo's build messages")?;
    let mut executable = None;
    for line in messages.lines() {
        let message: Value =
            serde_json::from_str(line).context("cannot read Cargo's build messages")?;
        if let Some(path) = message["executable"].as_str() {
            executable = Some(PathBuf::from(path));
        }
    }
    Ok(executable)
}

/// The shared target directory: `CARGO_TARGET_DIR`, or ferropy's cache
/// directory. Cargo runs in the package directory, so a relative
/// `CARGO_TARGET_DIR` is resolved against ours.
pub(super) fn target_dir() -> Result<PathBuf> {
    if let Some(target) = env::var_os("CARGO_TARGET_DIR").filter(|target| !target.is_empty()) {
        return path::absolute(target).context("cannot resolve CARGO_TARGET_DIR");
    }
    let strategy = etcetera::choose_base_strategy()
        .map_err(|error| anyhow!("cannot find the cache directory: {error}"))?;
    Ok(strategy.cache_dir().join("ferropy").join("target"))
}

fn missing_cargo(command: &Command, error: &io::Error) -> anyhow::Error {
    let program = command.get_program().display();
    if error.kind() == io::ErrorKind::NotFound {
        anyhow!("cannot find `{program}`: building needs Rust's cargo on PATH (https://rustup.rs)")
    } else {
        anyhow!("cannot run `{program}`: {error}")
    }
}
