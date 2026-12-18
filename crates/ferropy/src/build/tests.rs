use std::path::{Path, PathBuf};

#[test]
fn finds_a_library_that_would_replace_a_kept_path() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    let libraries = [
        PathBuf::from("python314.dll"),
        PathBuf::from("vcruntime140.dll"),
    ];
    let input = dir.join("VCRuntime140.DLL");
    let output = dir.join("app.exe");
    let found = super::collision(&[&input, &output], dir, &libraries).unwrap();
    assert_eq!(found, (dir.join("vcruntime140.dll"), input));
    let output = dir.join("python314.dll");
    assert_eq!(
        super::collision(&[&output], dir, &libraries).unwrap().1,
        output
    );
    let output = dir.join("app.exe");
    assert!(super::collision(&[&output, Path::new("app.py")], dir, &libraries).is_none());
}
