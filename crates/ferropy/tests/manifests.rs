use std::{fs, path::Path};

use toml::Table;

fn manifest(path: &str) -> Table {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .parse()
        .unwrap()
}

// The runtime that ferropy writes out builds the same sources as the
// workspace's runtime crate, so it must resolve the same dependencies,
// features and edition.
#[test]
fn written_runtime_matches_the_workspace_crate() {
    let written = manifest("runtime/Cargo.toml.in");
    let member = manifest("../ferropy-runtime/Cargo.toml");
    let workspace = manifest("../../Cargo.toml");
    assert_eq!(written["dependencies"], member["dependencies"]);
    assert_eq!(written["features"], member["features"]);
    assert_eq!(
        written["package"]["edition"],
        workspace["workspace"]["package"]["edition"]
    );
}

// The host that ferropy writes out builds the same sources as the
// workspace's host crate.
#[test]
fn written_host_matches_the_workspace_crate() {
    let written = manifest("host/Cargo.toml.in");
    let member = manifest("../ferropy-host/Cargo.toml");
    assert_eq!(written["dependencies"], member["dependencies"]);
    assert_eq!(written["build-dependencies"], member["build-dependencies"]);
}
