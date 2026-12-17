use std::{env, process::Command};

// The command that runs CPython `release`. Windows has no `pythonX.Y`
// commands, so its launcher picks the release. CI names the interpreter for
// `FERROPY_TEST_PYTHON`'s release in `FERROPY_TEST_CPYTHON`, since
// setup-python installs no `pythonX.Y` command on Windows either, and uv,
// which installs the free-threaded builds, need not put its commands on
// `PATH`.
pub fn cpython(release: &str) -> Command {
    match env::var_os("FERROPY_TEST_CPYTHON") {
        Some(path) if env::var("FERROPY_TEST_PYTHON").is_ok_and(|test| test == release) => {
            Command::new(path)
        }
        _ if cfg!(windows) => {
            let mut python = Command::new("py");
            python.arg(format!("-{release}"));
            python
        }
        _ => Command::new(format!("python{release}")),
    }
}
