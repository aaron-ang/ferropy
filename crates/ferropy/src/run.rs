use std::{
    ffi::OsString,
    process::{self, Command, ExitCode},
};

use anyhow::{Context, Result};
#[cfg(unix)]
use signal_hook::{consts, iterator::Signals, low_level};

use ferropy::build::Artifact;

pub(super) fn run(artifact: Artifact, args: &[OsString]) -> Result<ExitCode> {
    #[cfg(unix)]
    let _signals = Signals::new([consts::SIGINT, consts::SIGQUIT])?;
    #[cfg(windows)]
    ctrlc::set_handler(|| {})?;

    // Terminal interrupts reach the child too; wait for it before removing its files.
    let status = Command::new(artifact.path())
        .args(args)
        .status()
        .with_context(|| format!("cannot run {}", artifact.path().display()))?;
    drop(artifact);

    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt as _;

        if let Some(signal) = status.signal() {
            low_level::emulate_default_handler(signal)?;
        }
    }
    process::exit(status.code().unwrap_or(1))
}
