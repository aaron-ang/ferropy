use indoc::indoc;

use super::*;

#[test]
fn vendors_programs_with_their_siblings() {
    let manifest = Manifest {
        repository: String::new(),
        varying: BTreeMap::new(),
        add_data: BTreeMap::new(),
        skip: BTreeMap::from([("skipped.py".to_owned(), "reads input".to_owned())]),
        dir: PathBuf::new(),
    };
    let siblings = |paths: &[&str]| paths.iter().map(|&path| path.to_owned()).collect();
    let accepted: Vec<(&str, Vec<String>)> = vec![
        ("alone.py", siblings(&[])),
        ("skipped.py", siblings(&[])),
        ("imports_skipped.py", siblings(&["skipped.py"])),
        ("imports_dropped.py", siblings(&["imports_skipped.py"])),
        ("imports_rejected.py", siblings(&["rejected.py"])),
        ("imports_alone.py", siblings(&["alone.py"])),
    ];
    let vendorable = manifest.vendorable(
        accepted
            .iter()
            .map(|(path, siblings)| (*path, siblings.as_slice())),
    );
    assert_eq!(
        vendorable.into_iter().collect::<Vec<_>>(),
        ["alone.py", "imports_alone.py"]
    );
}

#[test]
fn finds_data_that_the_corpus_lacks() {
    let checkout = tempfile::tempdir().unwrap();
    fs::write(checkout.path().join("words.txt"), "").unwrap();
    let manifest: Manifest = toml::from_str(indoc! {r#"
        repository = ""

        [add-data]
        "app.py" = ["words.txt=.", "gone.txt=../data"]
    "#})
    .unwrap();
    assert_eq!(
        manifest.missing_data(checkout.path(), "app.py"),
        ["gone.txt"]
    );
}
