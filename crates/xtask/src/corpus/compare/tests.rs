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

fn run(code: i64, stdout: &str) -> Run {
    Run {
        code: Some(code),
        stdout: stdout.to_owned(),
        stderr: String::new(),
    }
}

/// The mismatch between two runs that differ, or `None` if the program is
/// nondeterministic. Each run is an exit code and stdout, or `None` if it
/// timed out.
fn judged(
    native: Option<(i64, &str)>,
    expected: Option<(i64, &str)>,
    varies: bool,
    again: Option<(i64, &str)>,
) -> Option<Mismatch> {
    let [native, expected, again] =
        [native, expected, again].map(|output| output.map(|(code, stdout)| run(code, stdout)));
    match judge(native.as_ref(), expected.as_ref(), varies, || Ok(again)).unwrap() {
        Behavior::Nondeterministic => None,
        Behavior::Mismatch(mismatch) => Some(mismatch),
        Behavior::Identical | Behavior::TimedOut => panic!("the runs differ"),
    }
}

#[test]
fn compares_all_that_cpython_repeats() {
    let judged = |native, expected, again| judged(native, expected, false, again);
    let a = Some((0, "a"));
    let b = Some((0, "b"));
    assert_eq!(judged(a, b, b), Some(Mismatch::Stdout));
    assert_eq!(judged(a, b, a), None);
    assert_eq!(judged(Some((1, "a")), a, a), Some(Mismatch::ExitCode));
    assert_eq!(judged(None, a, a), Some(Mismatch::BinaryTimedOut));
    assert_eq!(judged(a, None, None), Some(Mismatch::CPythonTimedOut));
}

#[test]
fn compares_only_the_exit_code_of_a_program_that_varies() {
    let judged = |native, expected, again| judged(native, expected, true, again);
    let failed = Some((1, "a"));
    let expected = Some((0, "b"));
    // CPython repeats itself by chance.
    assert_eq!(judged(Some((0, "a")), expected, expected), None);
    // Output that varies does not excuse the exit code or a hang.
    let again = Some((0, "c"));
    assert_eq!(judged(failed, expected, again), Some(Mismatch::ExitCode));
    assert_eq!(
        judged(None, expected, again),
        Some(Mismatch::BinaryTimedOut)
    );
    // The exit code varies too.
    assert_eq!(judged(failed, expected, Some((1, "c"))), None);
}

#[test]
fn settles_runs_that_agree_or_both_time_out() {
    let run = |stdout| run(0, stdout);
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
