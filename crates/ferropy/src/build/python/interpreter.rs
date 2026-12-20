use std::{
    env,
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context as _, Result, bail};
use ruff_db::system::SystemPath;
use serde::Deserialize;

use crate::{Release, python_version::Environment};

const PROBE: &str = "\
import json
import sys
import sysconfig

print(json.dumps({
    'executable': sys.executable,
    'version': list(sys.version_info),
    'suffix': sysconfig.get_config_var('EXT_SUFFIX'),
    'implementation': sys.implementation.name,
    'free_threaded': sysconfig.get_config_var('Py_GIL_DISABLED') == 1,
}))
";

#[derive(Deserialize)]
pub(super) struct Interpreter {
    pub(super) executable: PathBuf,
    pub(super) version: (u8, u8, u16, String, u16),
    pub(super) suffix: String,
    implementation: String,
    free_threaded: bool,
}

pub(super) fn discover(entry: &SystemPath, release: Release) -> Result<Interpreter> {
    if env::var_os("PYO3_CONFIG_FILE").is_some_and(|path| !path.is_empty()) {
        bail!(
            "PYO3_CONFIG_FILE cannot configure a Python extension target; unset it and select the interpreter with PYO3_PYTHON"
        );
    }
    if let Some(path) = env::var_os("PYO3_PYTHON") {
        let interpreter = probe(&mut Command::new(&path))
            .with_context(|| format!("cannot use PYO3_PYTHON={}", Path::new(&path).display()))?;
        if !interpreter.matches(release) {
            bail!("PYO3_PYTHON must select CPython {release}");
        }
        return Ok(interpreter);
    }
    let entry = dunce::canonicalize(entry)?;
    let entry = SystemPath::from_std_path(&entry).context("the extension path is not UTF-8")?;
    if let Some(executable) =
        Environment::discover(entry)?.and_then(|environment| environment.executable())
        && let Ok(interpreter) = probe(&mut Command::new(executable.as_std_path()))
        && interpreter.matches(release)
    {
        return Ok(interpreter);
    }
    let mut command = if cfg!(windows) {
        let mut command = Command::new("py");
        command.arg(format!("-{release}"));
        command
    } else {
        Command::new(format!("python{release}"))
    };
    if let Ok(interpreter) = probe(&mut command)
        && interpreter.matches(release)
    {
        return Ok(interpreter);
    }
    bail!("cannot find CPython {release}; set PYO3_PYTHON to its executable")
}

fn probe(command: &mut Command) -> Result<Interpreter> {
    let output = command
        .args(["-I", "-S", "-c", PROBE])
        .output()
        .context("cannot inspect the target Python interpreter")?;
    if !output.status.success() {
        bail!(
            "cannot inspect the target Python interpreter: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let interpreter: Interpreter = serde_json::from_slice(&output.stdout)
        .context("cannot read the target Python interpreter's configuration")?;
    if !interpreter.suffix.starts_with('.') || interpreter.suffix.contains(['/', '\\']) {
        bail!("invalid extension suffix {:?}", interpreter.suffix);
    }
    Ok(interpreter)
}

impl Interpreter {
    fn matches(&self, release: Release) -> bool {
        self.implementation == "cpython"
            && self.version.0 == release.version.major
            && self.version.1 == release.version.minor
            && self.free_threaded == release.free_threaded
    }
}
