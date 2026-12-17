use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use super::{Program, dirs};

// The CLI in `dir`, writing the runtime to and building into the shared
// target directory, and unpacking the programs it runs into the shared
// cache. Builds stay offline, with the versions pinned by `lock`.
pub fn ferropy(dir: &Path) -> Command {
    let mut ferropy = Command::new(env!("CARGO_BIN_EXE_ferropy"));
    ferropy
        .current_dir(dir)
        .env("CARGO_TARGET_DIR", dirs::target())
        .env("CARGO_NET_OFFLINE", "true")
        .env("FERROPY_CACHE_DIR", dirs::cache());
    ferropy
}

// Resolve the runtime's dependencies for the program `name` built in `dir`
// to the versions in the workspace lockfile, as the runtime's own tests do.
pub fn lock(dir: &Path, name: &str) {
    let package = dir.join(".ferropy").join(name);
    fs::create_dir_all(&package).unwrap();
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    fs::copy(workspace, package.join("Cargo.lock")).unwrap();
}

// The Rust that `ferropy check` wrote in `dir` for the program whose entry
// is `entry`.
pub fn generated_rust(dir: &Path, entry: &str) -> String {
    let entry = Path::new(entry);
    let package = dir
        .join(entry.parent().unwrap())
        .join(".ferropy")
        .join(entry.file_stem().unwrap());
    fs::read_to_string(package.join("src/main.rs")).unwrap()
}

// The report on a rejected program. `check` and a rejected build both exit
// with status 1, print the same report, report no internal error and write
// no files. Should a build get past the gate, it stays offline and builds
// into the tests' target directory.
pub fn rejection(program: impl Into<Program>, args: &[&str]) -> String {
    let program = program.into();
    let dir = dirs::tempdir();
    program.write(dir.path());
    let written = tree(dir.path());
    let [check, build] = ["check", "build"].map(|command| {
        let output = ferropy(dir.path())
            .arg(command)
            .args(args)
            .arg(program.entry())
            .output()
            .unwrap();
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{command}: {error}");
        // An internal error also exits with status 1, but reports no rejection.
        assert!(!error.contains("internal error"), "{command}: {error}");
        assert!(output.stdout.is_empty(), "{command}: {program:?}");
        assert_eq!(tree(dir.path()), written, "{command} wrote files");
        error
    });
    assert_eq!(check, build);
    check
}

// Every path below `dir`, sorted.
fn tree(dir: &Path) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            paths.extend(tree(&path));
        }
        paths.push(path);
    }
    paths.sort();
    paths
}

// The lines of a concise report other than its fallback notes, which
// follow each position with `info[fallback]`.
pub fn errors(report: &str) -> String {
    report
        .lines()
        .filter(|line| {
            !line
                .split_once(": ")
                .is_some_and(|(_, rest)| rest.starts_with("info[fallback] "))
        })
        .flat_map(|line| [line, "\n"])
        .collect()
}
