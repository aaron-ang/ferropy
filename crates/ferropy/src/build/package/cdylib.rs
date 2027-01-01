use std::path::Path;

use anyhow::{Context, Result};

use super::{crate_name, package_name};
use crate::RUST_EDITION;

pub(super) fn manifest(
    dir: &Path,
    name: &str,
    dependencies: &toml::Table,
    build_dependencies: Option<&toml::Table>,
) -> Result<String> {
    let package = package_name(dir, name)?;
    let library = crate_name(name);
    let mut manifest = toml::toml! {
        [package]
        name = (package)
        edition = (RUST_EDITION)
        publish = false

        [lib]
        name = (library)
        "crate-type" = ["cdylib"]

        [lints.rust]
        warnings = "allow"

        [profile.dev]
        panic = "unwind"

        [profile.release]
        panic = "unwind"

        [workspace]
    };
    manifest.insert(
        "dependencies".to_owned(),
        toml::Value::Table(dependencies.clone()),
    );
    if let Some(dependencies) = build_dependencies {
        manifest.insert(
            "build-dependencies".to_owned(),
            toml::Value::Table(dependencies.clone()),
        );
    }
    toml::to_string(&manifest).context("cannot serialize the shared-library manifest")
}
