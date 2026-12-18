use std::{fs, path::PathBuf};

use serde_json::json;

// The layout of python-build-standalone's Windows builds.
#[test]
fn splits_a_shared_build_between_the_binary_and_the_archive() {
    let python = tempfile::tempdir().unwrap();
    for file in [
        "install/python314.dll",
        "install/python3.dll",
        "install/vcruntime140.dll",
        "install/vcruntime140_1.dll",
        "install/DLLs/_ssl.pyd",
        "install/DLLs/_hashlib.pyd",
        "install/DLLs/_tkinter.pyd",
        "install/DLLs/libcrypto-3-x64.dll",
        "install/DLLs/libssl-3-x64.dll",
        "install/DLLs/tcl90.dll",
    ] {
        let path = python.path().join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, file).unwrap();
    }
    let crypto =
        json!({"name": "libcrypto-3-x64", "path_dynamic": "install/DLLs/libcrypto-3-x64.dll"});
    let metadata = json!({"build_info": {
        "core": {"shared_lib": "install/python314.dll"},
        "extensions": {
            "_ssl": [{"in_core": false, "shared_lib": "install/DLLs/_ssl.pyd", "links": [
                {"name": "ws2_32", "system": true},
                crypto,
                {"name": "libssl-3-x64", "path_dynamic": "install/DLLs/libssl-3-x64.dll"},
            ]}],
            "_hashlib": [{"in_core": false, "shared_lib": "install/DLLs/_hashlib.pyd", "links": [crypto]}],
            "_tkinter": [{"in_core": false, "shared_lib": "install/DLLs/_tkinter.pyd", "links": [
                {"name": "tcl90", "path_dynamic": "install/DLLs/tcl90.dll"},
            ]}],
            "_json": [{"in_core": true, "links": []}],
        },
    }});
    let libraries = super::list(python.path(), &metadata, &[]).unwrap();
    let paths: Vec<_> = libraries
        .iter()
        .map(|library| library.path.clone())
        .collect();
    let expected: Vec<PathBuf> = ["python314.dll", "vcruntime140.dll", "vcruntime140_1.dll"]
        .into_iter()
        .map(PathBuf::from)
        .collect();
    assert_eq!(paths, expected);
    let archived: Vec<_> = super::extensions(python.path(), &metadata)
        .unwrap()
        .into_iter()
        .map(|(_, name)| name)
        .collect();
    assert_eq!(
        archived,
        [
            "DLLs/_hashlib.pyd",
            "DLLs/_ssl.pyd",
            "DLLs/libcrypto-3-x64.dll",
            "DLLs/libssl-3-x64.dll",
        ]
    );

    let build = tempfile::tempdir().unwrap();
    super::place(&libraries, build.path()).unwrap();
    assert_eq!(
        fs::read_to_string(build.path().join("python314.dll")).unwrap(),
        "install/python314.dll"
    );
}
