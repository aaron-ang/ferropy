use std::{fmt::Write as _, fs, path::Path};

pub(super) fn write(manifest: &Path, out: &Path, edition: &str) {
    let read = |name: &str| {
        let path = manifest.join(name);
        println!("cargo::rerun-if-changed={}", path.display());
        fs::read_to_string(path).unwrap()
    };
    let versions = read(".python-versions");
    let all: Vec<_> = versions
        .lines()
        .map(|line| line.split('#').next().unwrap().trim())
        .filter(|line| !line.is_empty())
        .collect();
    let regular: Vec<_> = all
        .iter()
        .copied()
        .filter(|version| !version.ends_with('t'))
        .collect();
    let free: Vec<_> = all
        .iter()
        .copied()
        .filter(|version| version.ends_with('t'))
        .collect();
    assert_ne!(regular, [] as [&str; 0]);
    assert!(
        free.iter()
            .all(|version| regular.contains(&version.trim_end_matches('t')))
    );
    let default = read(".python-version");
    let default = default.trim();
    assert!(regular.contains(&default));
    let rust_versions = |releases: &[&str]| {
        releases
            .iter()
            .map(|version| {
                let (major, minor) = version.trim_end_matches('t').split_once('.').unwrap();
                let major: u8 = major.parse().unwrap();
                let minor: u8 = minor.parse().unwrap();
                format!("PythonVersion {{ major: {major}, minor: {minor} }}")
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let versions = rust_versions(&regular);
    let free_versions = rust_versions(&free);
    let code = format!(
        r"
/// Python releases supported by native compilation and differential tests.
pub const PYTHON_RELEASES: [&str; {}] = {:?};
/// Supported free-threaded Python releases.
pub const FREE_THREADED_PYTHON_RELEASES: [&str; {}] = {:?};
/// Representative Python release for development tools and CI.
pub const DEFAULT_PYTHON_RELEASE: &str = {:?};
pub(crate) const PYTHON_VERSIONS: [PythonVersion; {}] = [{versions}];
pub(crate) const FREE_THREADED_PYTHON_VERSIONS: [PythonVersion; {}] = [{free_versions}];
/// Rust edition used by emitted code and standalone generated crates.
pub const RUST_EDITION: &str = {edition:?};
",
        regular.len(),
        regular,
        free.len(),
        free,
        default,
        regular.len(),
        free.len(),
    );
    fs::write(out.join("config.rs"), code).unwrap();
    let mut code = String::from("macro_rules! configured_python_releases {\n");
    for (name, versions) in [
        ("regular", regular.clone()),
        ("free_threaded", free.clone()),
        ("default", vec![default]),
    ] {
        let entries = versions
            .iter()
            .map(|version| format!("{version:?} python_{}", version.replace('.', "_")))
            .collect::<Vec<_>>()
            .join(", ");
        writeln!(code, "(@{name} $macro:ident @$arm:ident $($args:tt)*) => {{ $crate::support::$macro! {{ @$arm [{entries},] $($args)* }} }};").unwrap();
    }
    code.push_str("}\npub(crate) use configured_python_releases;\n");
    fs::write(out.join("python_releases.rs"), code).unwrap();
}
