use std::{fs, io::Cursor, path::Path};

use ruff_db::system::SystemPathBuf;
use serde_json::json;
use zip::ZipArchive;

use crate::{build::fallback::distribution::Python, codegen::Sources};

// Lay out a static `CPython` build with one standard library module and a
// pyc that a run of its interpreter left.
fn python(dir: &Path) -> Python {
    let python = dir.join("build/python");
    let lib = python.join("install/lib/python3.14");
    fs::create_dir_all(lib.join("__pycache__")).unwrap();
    fs::create_dir_all(python.join("licenses")).unwrap();
    fs::write(lib.join("os.py"), "sep = '/'\n").unwrap();
    fs::write(lib.join("__pycache__/os.cpython-314.pyc"), [0; 16]).unwrap();
    fs::write(python.join("licenses/LICENSE.txt"), "license\n").unwrap();
    Python {
        name: "build".to_owned(),
        dir: python,
    }
}

fn names(archive: &[u8]) -> Vec<String> {
    let archive = ZipArchive::new(Cursor::new(archive)).unwrap();
    archive
        .file_names()
        .map(|name| name.unwrap().into_owned())
        .collect()
}

// The standard library is written beside the build once, and again only if
// that copy is damaged, without the build's pycs. A program's archive comes
// out the same whether it was written or read back, with the program's
// entries first.
#[test]
fn archives_the_cached_standard_library_after_the_program() {
    let dir = tempfile::tempdir().unwrap();
    let python = python(dir.path());
    let metadata = json!({
        "python_paths": {"data": "install", "stdlib": "install/lib/python3.14"},
        "build_info": {"core": {"static_lib": "libpython3.14.a"}},
    });
    let root = dir.path().join("program");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("main.py"), "import os\n").unwrap();
    let root = SystemPathBuf::from_path_buf(root).unwrap();
    let sources = Sources {
        python: "3.14".parse().unwrap(),
        modules: vec![root.join("main.py")],
        root,
        files: Vec::new(),
        native: None,
        units: 1,
    };
    let build = || super::archive(&sources, super::stdlib(&python, &metadata).unwrap()).unwrap();

    let written = build();
    let cached: Vec<_> = fs::read_dir(dir.path().join("build"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("stdlib-"))
        .collect();
    let [cached] = &cached[..] else {
        panic!("{cached:?}");
    };
    assert_eq!(build(), written);
    let cached = dir.path().join("build").join(cached);
    fs::write(&cached, "truncated").unwrap();
    assert_eq!(build(), written);
    let stdlib = [
        "lib/python3.14/os.py",
        "lib/python3.14/lib-dynload/",
        "ferropy-licenses/LICENSE.txt",
    ];
    assert_eq!(names(&fs::read(&cached).unwrap()), stdlib);
    let program = ["program/__main__.py", "program/main.py", "program/"];
    assert_eq!(names(&written), [&program[..], &stdlib[..]].concat());
}
