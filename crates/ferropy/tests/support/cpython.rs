use std::{env, path::Path, process::Command, sync::OnceLock};

// The command that runs CPython `release`. Windows has no `pythonX.Y`
// commands, so its launcher picks the release. CI names the interpreter for
// `FERROPY_TEST_PYTHON`'s release in `FERROPY_TEST_CPYTHON`, since
// setup-python installs no `pythonX.Y` command on Windows either, and uv,
// which installs the free-threaded builds, need not put its commands on
// `PATH`.
pub fn cpython(release: &str) -> Command {
    match env::var_os("FERROPY_TEST_CPYTHON") {
        Some(path) if env::var("FERROPY_TEST_PYTHON").is_ok_and(|test| test == release) => {
            static VERIFIED: OnceLock<()> = OnceLock::new();
            VERIFIED.get_or_init(|| verify(Path::new(&path), release));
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

fn verify(path: &Path, release: &str) {
    let display = path.display();
    let output = Command::new(path)
        .args([
            "-I",
            "-S",
            "-c",
            "import sys, sysconfig; print(sys.implementation.name, \
             f'{sys.version_info.major}.{sys.version_info.minor}' + \
             ('t' if sysconfig.get_config_var('Py_GIL_DISABLED') == 1 else ''))",
        ])
        .output()
        .unwrap_or_else(|error| panic!("cannot validate FERROPY_TEST_CPYTHON={display}: {error}"));
    assert!(
        output.status.success(),
        "cannot validate FERROPY_TEST_CPYTHON={display}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        actual.trim(),
        format!("cpython {release}"),
        "FERROPY_TEST_CPYTHON={display} must select CPython {release}"
    );
}
