use super::*;

#[test]
fn holds_only_what_zipimport_imports() {
    let names = [
        "foo.txt",
        "foo/data.txt",
        "bar.py",
        "pkg/__init__.pyc",
        "ns/x.py",
    ];
    let archive = Archive {
        path: PathBuf::new(),
        names: names.map(str::to_owned).to_vec(),
    };
    assert!(!archive.holds("foo"));
    assert!(archive.holds("bar"));
    assert!(archive.holds("pkg"));
    assert!(!archive.holds("ns"));
}
