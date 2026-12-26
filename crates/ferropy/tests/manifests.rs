use std::{collections::HashSet, fs, path::Path};

use cargo_metadata::{CargoOpt, DependencyKind, MetadataCommand};
use toml::{Table, Value};

fn manifest(path: &str) -> Table {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()))
        .parse()
        .unwrap()
}

fn member(path: &str) -> Table {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    let manifest = cargo_toml::Manifest::from_path(path).unwrap();
    toml::to_string(&manifest).unwrap().parse().unwrap()
}

fn written(name: &str) -> Table {
    fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("{name}/Cargo.toml.in")))
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn written_runtime_matches_the_workspace_crate() {
    let written = written("runtime");
    let member = member("../ferropy-runtime/Cargo.toml");
    let workspace = manifest("../../Cargo.toml");
    assert_eq!(written["dependencies"], member["dependencies"]);
    assert_eq!(written["features"], member["features"]);
    assert_eq!(
        written["package"]["edition"],
        workspace["workspace"]["package"]["edition"]
    );
}

#[test]
fn runtime_is_independent_of_python_and_the_compiler() {
    let metadata = MetadataCommand::new()
        .manifest_path(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml"))
        .features(CargoOpt::AllFeatures)
        .other_options(["--locked".to_owned()])
        .exec()
        .unwrap();
    let nodes = &metadata.resolve.as_ref().unwrap().nodes;
    let runtime = metadata
        .packages
        .iter()
        .find(|package| package.name == "ferropy-runtime")
        .unwrap();
    let mut seen = HashSet::new();
    let mut pending = vec![&runtime.id];
    while let Some(id) = pending.pop() {
        if !seen.insert(id) {
            continue;
        }
        let node = nodes.iter().find(|node| node.id == *id).unwrap();
        pending.extend(
            node.deps
                .iter()
                .filter(|dependency| {
                    dependency
                        .dep_kinds
                        .iter()
                        .any(|kind| kind.kind == DependencyKind::Normal)
                })
                .map(|dependency| &dependency.pkg),
        );
    }
    assert!(seen.len() > 1, "the runtime has dependencies to check");
    let forbidden: Vec<_> = seen
        .into_iter()
        .map(|id| metadata[id].name.as_str())
        .filter(|name| {
            ["ty", "ruff", "salsa", "pyo3"]
                .iter()
                .any(|prefix| name.starts_with(prefix))
        })
        .collect();
    assert!(forbidden.is_empty(), "the runtime depends on {forbidden:?}");
}

// The dependencies with the paths of other crates left out, which differ
// between the workspace and the crates ferropy writes out.
fn without_paths(dependencies: &Value) -> Value {
    let mut dependencies = dependencies.as_table().unwrap().clone();
    for (_, dependency) in &mut dependencies {
        if let Some(dependency) = dependency.as_table_mut() {
            dependency.remove("path");
        }
    }
    Value::Table(dependencies)
}

// The host that ferropy writes out builds the same sources as the
// workspace's host crate.
#[test]
fn written_host_matches_the_workspace_crate() {
    let written = written("host");
    let member = member("../ferropy-host/Cargo.toml");
    assert_eq!(
        without_paths(&written["dependencies"]),
        without_paths(&member["dependencies"])
    );
    assert_eq!(written["build-dependencies"], member["build-dependencies"]);
}

// The cpython crate that ferropy writes out builds the same sources as the
// workspace's cpython crate.
#[test]
fn written_cpython_matches_the_workspace_crate() {
    let written = written("cpython");
    let member = member("../ferropy-cpython/Cargo.toml");
    assert_eq!(
        without_paths(&written["dependencies"]),
        without_paths(&member["dependencies"])
    );
    assert_eq!(written["build-dependencies"], member["build-dependencies"]);
}
