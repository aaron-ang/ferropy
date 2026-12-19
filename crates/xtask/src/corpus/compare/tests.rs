use super::*;

#[test]
fn normalizes_paths_that_differ() {
    let binary = Path::new("/c/sorts/.ferropy/bubble/bubble.py");
    let unpacked = Path::new("/c/sorts/.ferropy/bubble/cache/run/ab12");
    let home = Path::new("/c/sorts/.ferropy/bubble/cache/stdlib/cd34");
    let paths = paths(
        binary,
        Some(unpacked),
        Some(home),
        "3.14",
        Path::new("/c"),
        "sorts/bubble.py",
        &[PathBuf::from("/py/lib")],
    );
    let run = "/c/sorts/.ferropy/bubble/cache/run/ab12";
    let cases = [
        (binary.to_str().unwrap().to_owned(), "<program>"),
        (format!("{run}/program/__main__.py"), "<program>"),
        (format!("{run}/program/bubble.py"), "<program>"),
        ("/c/sorts/bubble.py".to_owned(), "<program>"),
        ("sorts/bubble.py".to_owned(), "<program>"),
        (format!("{run}/program/helper.py"), "<library>/helper.py"),
        ("/c/sorts/helper.py".to_owned(), "<library>/helper.py"),
        (
            format!("{run}/program/requests/api.py"),
            "<library>/requests/api.py",
        ),
        (
            format!("{}/lib/python3.14/json/decoder.py", home.display()),
            "<library>/json/decoder.py",
        ),
        (
            "/py/lib/json/decoder.py".to_owned(),
            "<library>/json/decoder.py",
        ),
    ];
    for (text, expected) in cases {
        assert_eq!(normalize(text.as_bytes(), &paths), expected, "{text}");
    }
}

#[test]
fn settles_runs_that_agree_or_both_time_out() {
    let run = |stdout: &str| Run {
        code: Some(0),
        stdout: stdout.to_owned(),
        stderr: String::new(),
    };
    assert!(matches!(settled(None, None), Some(Behavior::TimedOut)));
    assert!(matches!(
        settled(Some(&run("a")), Some(&run("a"))),
        Some(Behavior::Identical)
    ));
    for (native, expected) in [
        (Some(run("a")), Some(run("b"))),
        (None, Some(run("a"))),
        (Some(run("a")), None),
    ] {
        assert!(settled(native.as_ref(), expected.as_ref()).is_none());
    }
}

#[test]
fn finds_the_unpacked_archive() {
    let cache = tempfile::tempdir().unwrap();
    let run = cache.path().join("run");
    assert_eq!(unpacked(&run).unwrap(), None);
    fs::create_dir_all(run.join(".tmpab12")).unwrap();
    fs::write(run.join("ab12.lock"), "").unwrap();
    assert_eq!(unpacked(&run).unwrap(), None);
    fs::create_dir(run.join("ab12")).unwrap();
    assert_eq!(unpacked(&run).unwrap(), Some(run.join("ab12")));
}
