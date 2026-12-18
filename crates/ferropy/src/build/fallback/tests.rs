use std::{
    fs::{self, File},
    path::Path,
    time::{Duration, SystemTime},
};

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

fn age(path: &Path, time: SystemTime) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

// A copy that the target directory built before another one, or whose
// executable something else rebuilt, comes out newer than the last build,
// so Cargo rebuilds it. A copy built last stays as it is, so Cargo reuses
// its build.
#[test]
fn refresh_dates_a_copy_after_the_last_build() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("target");
    fs::create_dir_all(&target).unwrap();
    let copies = ["a", "b"].map(|name| {
        let copy = dir.path().join(name);
        fs::create_dir_all(copy.join("src")).unwrap();
        fs::write(copy.join("src/main.rs"), name).unwrap();
        copy
    });
    let [a, b] = &copies;
    let source = a.join("src/main.rs");
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1);
    let executable = target.join("host");
    let build = |copy: &Path, contents: &str| {
        super::refresh(copy, &target).unwrap();
        fs::write(&executable, contents).unwrap();
        super::record(copy, &target, &executable).unwrap();
    };

    build(a, "a");
    age(&source, long_ago);
    super::refresh(a, &target).unwrap();
    assert_eq!(modified(&source), long_ago);

    build(b, "b");
    super::refresh(a, &target).unwrap();
    assert!(modified(&source) >= modified(&executable));

    build(a, "a");
    age(&source, long_ago);
    fs::write(&executable, "older").unwrap();
    super::refresh(a, &target).unwrap();
    assert!(modified(&source) >= modified(&executable));
}
