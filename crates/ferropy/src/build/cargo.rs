use std::{
    env,
    ffi::OsStr,
    io,
    path::{self, Path, PathBuf},
    process::{Command, Stdio},
};

use anyhow::{Context, Result, anyhow, bail};
use cargo_metadata::{Artifact, CrateType, Message, camino::Utf8PathBuf};
use etcetera::BaseStrategy;

use super::Profile;

pub(super) fn build(
    dir: &Path,
    target: &Path,
    profile: Profile,
    variables: &[(&str, &OsStr)],
) -> Result<Option<PathBuf>> {
    Ok(artifacts(dir, target, profile, variables, None)?
        .into_iter()
        .rev()
        .find_map(|artifact| artifact.executable.map(Utf8PathBuf::into_std_path_buf)))
}

pub(super) struct SharedLibrary {
    pub(super) library: PathBuf,
    pub(super) import_library: Option<PathBuf>,
}

pub(super) fn shared_library(
    dir: &Path,
    target: &Path,
    profile: Profile,
    variables: &[(&str, &OsStr)],
) -> Result<SharedLibrary> {
    let output = path::absolute(dir.join("artifacts"))
        .context("cannot resolve the shared-library artifact directory")?;
    let artifact = artifacts(dir, &output, profile, variables, Some(target))?
        .into_iter()
        .rev()
        .find(|artifact| artifact.target.crate_types.contains(&CrateType::CDyLib))
        .context("Cargo did not report the shared library")?;
    let library = artifact
        .filenames
        .iter()
        .find(|path| {
            path.extension()
                .is_some_and(|extension| matches!(extension, "so" | "dylib" | "dll"))
        })
        .context("Cargo did not report a shared-library file")?
        .clone()
        .into_std_path_buf();
    let import_library = artifact
        .filenames
        .into_iter()
        .find(|path| path.extension() == Some("lib") || path.as_str().ends_with(".dll.a"))
        .map(Utf8PathBuf::into_std_path_buf)
        .or_else(|| {
            if !cfg!(windows) {
                return None;
            }
            let stem = library.file_stem()?.to_str()?;
            [
                library.with_added_extension("lib"),
                library.with_added_extension("a"),
                library.with_file_name(format!("lib{stem}.dll.a")),
            ]
            .into_iter()
            .find(|path| path.is_file())
        });
    Ok(SharedLibrary {
        library,
        import_library,
    })
}

fn artifacts(
    dir: &Path,
    target: &Path,
    profile: Profile,
    variables: &[(&str, &OsStr)],
    intermediates: Option<&Path>,
) -> Result<Vec<Artifact>> {
    let mut cargo = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo
        .current_dir(dir)
        .args(["build", "--message-format=json-render-diagnostics"])
        .env("CARGO_TARGET_DIR", target)
        .envs(variables.iter().copied());
    if let Some(intermediates) = intermediates
        && env::var_os("CARGO_BUILD_BUILD_DIR").is_none_or(|path| path.is_empty())
    {
        cargo.env("CARGO_BUILD_BUILD_DIR", intermediates);
    }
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

    Message::parse_stream(output.stdout.as_slice())
        .filter_map(|message| match message {
            Ok(Message::CompilerArtifact(artifact)) => Some(Ok(artifact)),
            Err(error) => Some(Err(error).context("cannot read Cargo's build messages")),
            _ => None,
        })
        .collect()
}

/// `CARGO_TARGET_DIR`, or ferropy's cache directory. Cargo runs in the
/// package directory, so a relative `CARGO_TARGET_DIR` is resolved here first.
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
