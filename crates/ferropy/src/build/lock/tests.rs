use std::{env, fs::TryLockError};

#[test]
fn holds_one_program_and_leaves_others_free() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join(".ferropy").join("app");
    let held = super::acquire(&app, "app").unwrap();
    let second = super::open(&app, "app").unwrap();
    assert!(matches!(second.try_lock(), Err(TryLockError::WouldBlock)));
    let other = dir.path().join(".ferropy").join("app2");
    drop(super::acquire(&other, "app2").unwrap());
    drop(held);
    second.try_lock().unwrap();
}

#[test]
fn takes_a_name_no_executable_has() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        ".ferropy.lock",
        "ferropy.lock",
        ".ferropy",
        "ferropy",
        "app",
    ] {
        let executable = dir
            .path()
            .join(format!("{name}{}", env::consts::EXE_SUFFIX));
        assert_ne!(super::path(dir.path(), name), executable, "{name}");
    }
}
