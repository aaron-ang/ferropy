//! A panic in native code that `CPython` called must end the process, so
//! Python code can never catch it.

#![cfg(not(no_python))]

mod support;

use std::{env, process::Command};

use ferropy_cpython::guard;

const CHILD: &str = "FERROPY_GUARD_CHILD";

#[test]
fn a_panic_is_fatal() {
    if env::var_os(CHILD).is_some() {
        support::python(|_| guard(|| panic!("native bug")));
        return;
    }
    assert_eq!(support::python(|_| guard(|| 1)), 1);
    // Run this test again in a child process, which must abort.
    let output = Command::new(env::current_exe().unwrap())
        .args(["--exact", "a_panic_is_fatal", "--nocapture"])
        .env(CHILD, "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(stderr.contains("native bug"), "{stderr}");
    assert!(
        stderr.contains("Fatal Python error: ")
            && stderr.contains("ferropy internal error: native code panicked"),
        "{stderr}"
    );
}
