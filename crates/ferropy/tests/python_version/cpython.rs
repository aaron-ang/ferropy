use std::{
    env,
    process::{Command, Output},
};

use crate::support::{self, per_release};

per_release!(free_threaded: matching_override, wrong_release, wrong_threading);

fn probe(python: &str, requested: &str) -> Output {
    let executable =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "cpython::override_probe",
            "--ignored",
            "--nocapture",
        ])
        .env("FERROPY_TEST_CPYTHON", executable.trim())
        .env("FERROPY_TEST_PYTHON", requested)
        .output()
        .unwrap()
}

fn matching_override(python: &str) {
    let output = probe(python, python);
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn wrong_release(python: &str) {
    let (major, minor) = python.trim_end_matches('t').split_once('.').unwrap();
    let requested = format!("{major}.{}", minor.parse::<u8>().unwrap() + 1);
    assert_mismatch(python, &requested);
}

fn wrong_threading(python: &str) {
    let requested = python
        .strip_suffix('t')
        .map_or_else(|| format!("{python}t"), str::to_owned);
    assert_mismatch(python, &requested);
}

fn assert_mismatch(python: &str, requested: &str) {
    let output = probe(python, requested);
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    // The selected interpreter's path is machine-specific.
    assert!(
        stderr.contains(&format!("must select CPython {requested}"))
            && stderr.contains(&format!("cpython {python}")),
        "{stderr}"
    );
}

#[test]
#[ignore = "invoked in a subprocess with an isolated interpreter override"]
fn override_probe() {
    let release = env::var("FERROPY_TEST_PYTHON").unwrap();
    for _ in 0..2 {
        assert_eq!(
            support::stdout(support::cpython(&release).args(["-c", "print('validated')"])),
            support::text_mode("validated\n")
        );
    }
}
