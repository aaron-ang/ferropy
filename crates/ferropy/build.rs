//! Embed the sources of the crates that ferropy writes out for the programs
//! it builds. Every `.rs` file is embedded, so new modules need no list and
//! editor backups stay out.

use std::{
    env,
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
};

fn main() {
    println!("cargo::rerun-if-env-changed=FERROPY_TEST_PYTHON");
    println!("cargo::rustc-check-cfg=cfg(test_python)");
    println!("cargo::rustc-check-cfg=cfg(test_python, values(any()))");
    if let Ok(release) = env::var("FERROPY_TEST_PYTHON") {
        println!("cargo::rustc-cfg=test_python");
        println!("cargo::rustc-cfg=test_python={release:?}");
    }
    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for name in ["runtime", "cpython", "host"] {
        let root = manifest_dir.join(name);
        println!("cargo::rerun-if-changed={}", root.display());
        let mut files = Vec::new();
        collect(&root, &mut files);
        files.sort();

        let mut code = String::from("&[\n");
        for path in files {
            let relative: Vec<_> = path
                .strip_prefix(&root)
                .unwrap()
                .iter()
                .map(|part| part.to_str().expect("embedded paths are UTF-8"))
                .collect();
            writeln!(
                code,
                "    ({:?}, include_str!({:?})),",
                relative.join("/"),
                path.to_str().expect("embedded paths are UTF-8")
            )
            .unwrap();
        }
        code.push_str("]\n");
        fs::write(out.join(format!("{name}_sources.rs")), code).unwrap();
    }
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
