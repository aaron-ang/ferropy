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

fn run(stdout: &str, stderr: &str) -> Run {
    Run {
        code: Some(0),
        stdout: stdout.to_owned(),
        stderr: stderr.to_owned(),
    }
}

fn exits(code: i64, stdout: &str) -> Run {
    Run {
        code: Some(code),
        ..run(stdout, "")
    }
}

/// What remains of the binary's `native` runs against `CPython`'s.
fn mismatch<const N: usize, const M: usize>(
    native: [Run; N],
    expected: [Run; M],
) -> Option<Mismatch> {
    let side = |finished| Side {
        finished,
        timed_out: false,
    };
    Runs {
        native: side(native.into()),
        expected: side(expected.into()),
    }
    .mismatch()
}

fn stdout<const N: usize, const M: usize>(
    native: [&str; N],
    expected: [&str; M],
) -> Option<Mismatch> {
    mismatch(
        native.map(|stdout| run(stdout, "")),
        expected.map(|stdout| run(stdout, "")),
    )
}

#[test]
fn settles_runs_that_agree_or_both_time_out() {
    assert!(matches!(settled(None, None), Some(Behavior::TimedOut)));
    assert!(matches!(
        settled(Some(&run("a", "")), Some(&run("a", ""))),
        Some(Behavior::Identical)
    ));
    for (native, expected) in [
        (Some(run("a", "")), Some(run("b", ""))),
        (None, Some(run("a", ""))),
        (Some(run("a", "")), None),
    ] {
        assert!(settled(native.as_ref(), expected.as_ref()).is_none());
    }
}

#[test]
fn excuses_output_that_varies() {
    for (native, expected) in [
        // A timestamp in every run.
        (["[0.008]\n", "[0.010]\n"], ["[0.018]\n", "[0.019]\n"]),
        // The order of a set.
        (["{a, b}\n", "{b, a}\n"], ["{b, a}\n", "{a, b}\n"]),
        // A random choice, and a line that depends on it.
        (["3\nodd\n", "2\neven\n"], ["2\neven\n", "5\nodd\n"]),
        (["1\n2\n", "2\n"], ["\n2\n", "2\n3\n"]),
        // By chance, CPython has printed the same line in every run so far.
        (["0.1\nlost\n", "0.2\nwon\n"], ["0.3\nwon\n", "0.4\nwon\n"]),
    ] {
        assert!(
            stdout(native, expected).is_none(),
            "{native:?} {expected:?}"
        );
    }
}

#[test]
fn keeps_output_that_cpython_repeats() {
    for (native, expected) in [
        (["1\n", "1\n"], ["2\n", "2\n"]),
        (["1\n", "3\n"], ["2\n", "2\n"]),
        // The order and number of lines.
        (["b\na\n", "b\na\n"], ["a\nb\n", "a\nb\n"]),
        (["a\n", "a\n"], ["a\na\n", "a\na\n"]),
        // Beside a line that varies.
        (["1\n0.1\n", "1\n0.2\n"], ["2\n0.3\n", "2\n0.4\n"]),
        (["0.1\n1\n", "0.2\n1\n"], ["0.3\n2\n", "0.4\n2\n"]),
        (["0.1\n", "0.2\n"], ["0.3\n2\n", "0.4\n2\n"]),
        (["0.1\nx\n", "0.2\nx\n"], ["0.3\n", "0.4\n"]),
        (
            ["0.1\nb\na\n", "0.2\nb\na\n"],
            ["0.3\na\nb\n", "0.4\na\nb\n"],
        ),
        (["0.1\na\n", "0.2\na\n"], ["0.3\na\na\n", "0.4\na\na\n"]),
        (["b\nb\na\n", "b\nb\na\n"], ["a\na\nb\n", "b\na\na\n"]),
        // On the same line as a value that varies.
        (
            ["time=1 result=42\n", "time=2 result=42\n"],
            ["time=3 result=0\n", "time=4 result=0\n"],
        ),
        (
            ["result=1,time=0.1\n", "result=1,time=0.2\n"],
            ["result=0,time=0.3\n", "result=0,time=0.4\n"],
        ),
        (
            ["time=1 left 1 right 2\n", "time=2 left 1 right 2\n"],
            ["time=3 left 2 right 1\n", "time=4 left 2 right 1\n"],
        ),
        // The binary stops where CPython prints a line that varies.
        (["1\n", "1\n"], ["1\n0.3\n", "1\n0.4\n"]),
    ] {
        assert!(
            stdout(native, expected) == Some(Mismatch::Stdout),
            "{native:?} {expected:?}"
        );
    }
}

#[test]
fn keeps_what_only_the_binary_varies() {
    assert!(stdout(["1\n", "2\n"], ["2\n"]) == Some(Mismatch::Intermittent));
    // CPython's output varies, but not its exit code.
    assert!(
        mismatch(
            [exits(1, "0.1\n"), exits(0, "0.2\n")],
            [exits(0, "0.3\n"), exits(0, "0.4\n")],
        ) == Some(Mismatch::Intermittent)
    );
}

#[test]
fn judges_exit_code_and_streams_apart() {
    let expected = || [exits(0, "0.3\n"), exits(0, "0.4\n")];
    assert!(
        mismatch([exits(1, "0.1\n"), exits(1, "0.2\n")], expected()) == Some(Mismatch::ExitCode)
    );
    assert!(
        mismatch(
            [run("0.1\n", "warning\n"), run("0.2\n", "warning\n")],
            expected()
        ) == Some(Mismatch::Stderr)
    );
    // An assertion about a random number fails in some runs.
    assert!(
        mismatch(
            [exits(1, "0.1\n"), exits(1, "0.2\n")],
            [exits(1, "0.3\n"), exits(0, "0.4\n")],
        )
        .is_none()
    );
    // CPython never exits this way.
    assert!(
        mismatch(
            [exits(101, "0.1\n"), exits(101, "0.2\n")],
            [exits(1, "0.3\n"), exits(0, "0.4\n")],
        ) == Some(Mismatch::ExitCode)
    );
}

#[test]
fn compares_only_runs_that_finish() {
    let mut runs = Runs::default();
    runs.native.add(None);
    runs.expected.add(Some(run("a", "")));
    assert!(runs.mismatch() == Some(Mismatch::BinaryTimedOut));
    runs.native.add(Some(run("b", "")));
    assert!(runs.mismatch() == Some(Mismatch::Stdout));

    // CPython always finishes.
    let mut runs = Runs::default();
    runs.native.add(None);
    runs.native.add(Some(run("a", "")));
    runs.expected.add(Some(run("a", "")));
    assert!(runs.mismatch() == Some(Mismatch::Intermittent));
    runs.expected.add(None);
    assert!(runs.mismatch().is_none());

    let mut runs = Runs::default();
    runs.native.add(Some(run("a", "")));
    runs.expected.add(None);
    assert!(runs.mismatch() == Some(Mismatch::CPythonTimedOut));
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
