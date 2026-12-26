use std::{env, path::Path, process::Command, sync::OnceLock};

// CI selects its managed interpreter through PYO3_PYTHON. Versioned
// executables serve multi-release runs; Windows can also use its launcher.
pub fn cpython(release: &str) -> Command {
    let executable = format!("python{release}");
    match env::var_os("PYO3_PYTHON") {
        Some(path) if env::var("FERROPY_TEST_PYTHON").is_ok_and(|test| test == release) => {
            static VERIFIED: OnceLock<()> = OnceLock::new();
            VERIFIED.get_or_init(|| verify(Path::new(&path), release));
            Command::new(path)
        }
        #[cfg(windows)]
        _ => match which::which(&executable) {
            Ok(path) => Command::new(path),
            Err(_) => {
                let mut python = Command::new("py");
                python.arg(format!("-{release}"));
                python
            }
        },
        #[cfg(not(windows))]
        _ => Command::new(executable),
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
        .unwrap_or_else(|error| panic!("cannot validate PYO3_PYTHON={display}: {error}"));
    assert!(
        output.status.success(),
        "cannot validate PYO3_PYTHON={display}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let actual = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        actual.trim(),
        format!("cpython {release}"),
        "PYO3_PYTHON={display} must select CPython {release}"
    );
}
