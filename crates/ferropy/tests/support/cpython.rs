#[cfg(windows)]
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{LazyLock, Mutex},
};
use std::{env, path::Path, process::Command, sync::OnceLock};

// CI selects its managed interpreter through PYO3_PYTHON. Versioned
// executables serve multi-release runs.
pub fn cpython(release: &str) -> Command {
    let executable = format!("python{release}");
    match env::var_os("PYO3_PYTHON") {
        Some(path) if env::var("FERROPY_TEST_PYTHON").is_ok_and(|test| test == release) => {
            static VERIFIED: OnceLock<()> = OnceLock::new();
            VERIFIED.get_or_init(|| verify(Path::new(&path), release));
            Command::new(path)
        }
        #[cfg(windows)]
        _ => Command::new(interpreter(release, &executable)),
        #[cfg(not(windows))]
        _ => Command::new(executable),
    }
}

// The interpreter that the launcher of `release` starts, which is uv's for a
// managed Python and `py` otherwise. uv's launcher writes a warning to stderr,
// after the program's own output, when Python exits before the launcher can add
// it to a job object.
#[cfg(windows)]
fn interpreter(release: &str, executable: &str) -> PathBuf {
    static FOUND: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(Mutex::default);
    let known = FOUND.lock().unwrap().get(release).cloned();
    if let Some(path) = known {
        return path;
    }
    let mut launcher = if let Ok(path) = which::which(executable) {
        Command::new(path)
    } else {
        let mut launcher = Command::new("py");
        launcher.arg(format!("-{release}"));
        launcher
    };
    launcher
        .env("PYTHONUTF8", "1")
        .args(["-S", "-c", "import sys; print(sys.executable)"]);
    let path = PathBuf::from(super::stdout(&mut launcher).trim());
    FOUND
        .lock()
        .unwrap()
        .insert(release.to_owned(), path.clone());
    path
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
