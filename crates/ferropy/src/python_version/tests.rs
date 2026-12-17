use std::str::FromStr;

use ruff_python_ast::PythonVersion;

use super::Release;

#[test]
fn parses_releases_as_uv_spells_them() {
    for (text, version, free_threaded) in [
        ("3.14", PythonVersion::PY314, false),
        ("3.14t", PythonVersion::PY314, true),
        ("3.15t", PythonVersion::PY315, true),
    ] {
        let release = Release::from_str(text).unwrap();
        assert_eq!(
            release,
            Release {
                version,
                free_threaded
            }
        );
        assert_eq!(release.to_string(), text);
    }
}

#[test]
fn rejects_free_threaded_builds_that_do_not_exist() {
    assert_eq!(
        Release::from_str("3.12t"),
        Err("Python 3.12 has no free-threaded build".to_owned())
    );
    assert_eq!(
        Release::from_str("3.13t"),
        Err("ferropy supports free-threaded builds from Python 3.14, not 3.13".to_owned())
    );
    assert!(Release::from_str("3.14tt").is_err());
}
