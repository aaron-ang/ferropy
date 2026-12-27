use std::{
    env::consts::{DLL_PREFIX, DLL_SUFFIX},
    fs,
    path::Path,
};

use serde_json::{Value, json};

fn find(directories: &[&str], files: &[&str], metadata: &Value) -> [Vec<String>; 2] {
    let python = tempfile::tempdir().unwrap();
    for directory in directories {
        fs::create_dir_all(python.path().join(directory)).unwrap();
    }
    for file in files {
        let path = python.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, "").unwrap();
    }
    let tk = super::find(python.path(), metadata).unwrap();
    let relative = |path: &Path| {
        let path = path.strip_prefix(python.path()).unwrap();
        path.to_str().unwrap().replace('\\', "/")
    };
    [tk.libraries, tk.scripts].map(|paths| paths.iter().map(|path| relative(path)).collect())
}

// The layout of python-build-standalone's Unix builds, whose metadata names
// neither the directories of Tcl itself nor where its libraries are.
#[test]
fn finds_the_directories_and_libraries_of_a_unix_build() {
    let library = |name: &str| format!("install/lib/{DLL_PREFIX}{name}{DLL_SUFFIX}");
    let (tcl, tk) = (library("tcl9.0"), library("tcl9tk9.0"));
    let module = "install/lib/python3.14/lib-dynload/_tkinter.so";
    let [libraries, scripts] = find(
        &[
            "install/lib/itcl4.3.9",
            "install/lib/pkgconfig",
            "install/lib/tcl9",
            "install/lib/tcl9.0",
            "install/lib/tk9.0",
        ],
        &[module, &tcl, &tk, &library("ncursesw")],
        &json!({
            "tcl_library_path": "install/lib",
            "tcl_library_paths": ["itcl4.3.9", "tk9.0"],
            "build_info": {"extensions": {"_tkinter": [{"shared_lib": module, "links": [
                {"name": "X11", "path_static": "build/lib/libX11.a"},
                {"name": "pthread", "system": true},
                {"name": "tcl9.0", "system": true},
                {"name": "tcl9tk9.0", "system": true},
            ]}]}},
        }),
    );
    let mut expected = [module, &tcl, &tk];
    expected.sort_unstable();
    assert_eq!(libraries, expected);
    assert_eq!(
        scripts,
        [
            "install/lib/itcl4.3.9",
            "install/lib/tcl9",
            "install/lib/tcl9.0",
            "install/lib/tk9.0",
        ]
    );
}

// The layout of python-build-standalone's Windows builds with Tcl 8.
#[test]
fn finds_the_directories_and_libraries_of_a_windows_build() {
    let module = "install/DLLs/_tkinter.pyd";
    let [libraries, scripts] = find(
        &[
            "install/tcl/nmake",
            "install/tcl/tcl8",
            "install/tcl/tcl8.6",
            "install/tcl/tk8.6",
        ],
        &[module, "install/tcl/tcl86t.lib"],
        &json!({
            "tcl_library_path": "install/tcl",
            "tcl_library_paths": ["tcl8", "tcl8.6", "tk8.6"],
            "build_info": {"extensions": {"_tkinter": [{"shared_lib": module, "links": [
                {"name": "tcl86t", "path_dynamic": "install/DLLs/tcl86t.dll"},
                {"name": "tk86t", "path_dynamic": "install/DLLs/tk86t.dll"},
            ]}]}},
        }),
    );
    assert_eq!(
        libraries,
        [module, "install/DLLs/tcl86t.dll", "install/DLLs/tk86t.dll"]
    );
    assert_eq!(
        scripts,
        [
            "install/tcl/tcl8",
            "install/tcl/tcl8.6",
            "install/tcl/tk8.6"
        ]
    );
}
