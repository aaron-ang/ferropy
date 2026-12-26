use super::*;

#[test]
fn holds_only_what_zipimport_imports() {
    let names = [
        "foo.txt",
        "foo/data.txt",
        "bar.py",
        "pkg/__init__.pyc",
        "ns/x.py",
        "entry/",
    ];
    let archive = Archive {
        path: PathBuf::new(),
        names: names.map(str::to_owned).to_vec(),
    };
    assert!(!archive.holds("foo"));
    assert!(archive.holds("bar"));
    assert!(archive.holds("pkg"));
    assert!(!archive.holds("ns"));
    assert!(archive.holds("ns/x"));
    assert!(archive.is_dir("entry", 13));
    assert!(!archive.is_dir("ns", 13));
    assert!(archive.is_dir("ns", 14));
    assert!(!archive.is_dir("bar", 14));
}
