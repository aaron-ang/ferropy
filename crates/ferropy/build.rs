//! Embed the runtime's sources, which ferropy writes out for the programs it
//! builds. Every Rust file under `runtime/src` is embedded, so new modules
//! need no list to keep up to date, and stray files such as editor backups
//! are left out.

use std::{
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

fn main() {
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let src = manifest_dir.join("runtime").join("src");
    println!("cargo::rerun-if-changed={}", src.display());
    let mut files = Vec::new();
    collect(&src, &mut files);
    files.sort();

    let mut code = String::from("&[\n");
    for path in files {
        let relative: Vec<_> = path
            .strip_prefix(&src)
            .unwrap()
            .iter()
            .map(|part| part.to_str().expect("runtime paths are UTF-8"))
            .collect();
        writeln!(
            code,
            "    ({:?}, include_str!({:?})),",
            relative.join("/"),
            path.to_str().expect("runtime paths are UTF-8")
        )
        .unwrap();
    }
    code.push_str("]\n");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("runtime_sources.rs"), code).unwrap();
}

fn collect(dir: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            collect(&path, files);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            files.push(path);
        }
    }
}
