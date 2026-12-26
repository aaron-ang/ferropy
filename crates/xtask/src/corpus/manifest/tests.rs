use indoc::indoc;

use super::*;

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
