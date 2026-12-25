use indoc::indoc;

use crate::support::Program;
use crate::{differential, native, support};

support::per_release!(
    stdout_precedes_uncaught_error,
    failed_shutdown_flush,
    stdout_reader_closes_after_first_line,
    unbuffered_environment,
);

fn stdout_precedes_uncaught_error(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(indoc! {"
        xs = [1]
        print('before', end='')
        print(xs[5])
    "});
    let checked = differential::check(&dir, &program, python);
    assert!(checked.status.success(), "{checked:?}");
    let rust = support::generated_rust(&dir, program.entry());
    let path = dir.join("combined");
    let expected = support::combined_output(
        &mut differential::cpython_command(python, dir.join(program.entry())),
        &path,
    );
    let actual = support::combined_output(&mut native::native(&dir, &rust, python), &path);
    assert_eq!(actual.status.code(), expected.status.code());
    for output in [expected, actual] {
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.starts_with("before"), "{text}");
        assert!(
            text.ends_with(&support::text_mode("IndexError: list index out of range\n")),
            "{text}"
        );
    }
}

fn failed_shutdown_flush(python: &str) {
    let dir = support::test_dir();
    let sources = [
        "print('hello')\n",
        "print('hello', flush=True)\n",
        "print('x' * 100000)\n",
        indoc! {"
            xs = [1]
            print('before', end='')
            print(xs[5])
        "},
        indoc! {"
            for i in range(200000):
                print(i)
        "},
    ];
    for source in sources {
        let program = Program::from(source);
        let checked = differential::check(&dir, &program, python);
        assert!(checked.status.success(), "{checked:?}");
        let rust = support::generated_rust(&dir, program.entry());
        let expected = support::closed_stdout(&mut differential::cpython_command(
            python,
            dir.join(program.entry()),
        ));
        let actual = support::closed_stdout(&mut native::native(&dir, &rust, python));
        assert_eq!(
            actual.status.code(),
            expected.status.code(),
            "{python}: {source}\n{actual:?}"
        );
        let expected = String::from_utf8(expected.stderr).unwrap();
        let actual = String::from_utf8(actual.stderr).unwrap();
        // Tracebacks contain the source path and differ between releases.
        assert_eq!(
            actual.lines().last(),
            expected.lines().last(),
            "{python}: {source}"
        );
        for family in [
            "Exception ignored in: <_io.TextIOWrapper name='<stdout>'",
            "Exception ignored on flushing sys.stdout:",
            "Exception ignored while flushing sys.stdout:",
        ] {
            assert_eq!(
                actual.contains(family),
                expected.contains(family),
                "{python}: {source}\n{actual}"
            );
        }
    }
}

fn stdout_reader_closes_after_first_line(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(indoc! {"
        for i in range(200000):
            print(i)
    "});
    let checked = differential::check(&dir, &program, python);
    assert!(checked.status.success(), "{checked:?}");
    let rust = support::generated_rust(&dir, program.entry());
    let expected = support::close_stdout_after_line(&mut differential::cpython_command(
        python,
        dir.join(program.entry()),
    ));
    let actual = support::close_stdout_after_line(&mut native::native(&dir, &rust, python));
    assert_eq!(actual.stdout, expected.stdout);
    assert_eq!(
        actual.status.code(),
        expected.status.code(),
        "{python}: {actual:?}"
    );
    // Tracebacks contain the source path and differ between releases.
    assert_eq!(
        String::from_utf8(actual.stderr).unwrap().lines().last(),
        String::from_utf8(expected.stderr).unwrap().lines().last(),
    );
}

fn unbuffered_environment(python: &str) {
    let dir = support::test_dir();
    for source in ["print('hello')\n", "print('hello', end='')\n"] {
        let program = Program::from(source);
        let checked = differential::check(&dir, &program, python);
        assert!(checked.status.success(), "{checked:?}");
        let rust = support::generated_rust(&dir, program.entry());
        for value in [None, Some(""), Some("0"), Some("1")] {
            let mut expected = differential::cpython_command(python, dir.join(program.entry()));
            let mut actual = native::native(&dir, &rust, python);
            for command in [&mut expected, &mut actual] {
                if let Some(value) = value {
                    command.env("PYTHONUNBUFFERED", value);
                } else {
                    command.env_remove("PYTHONUNBUFFERED");
                }
            }
            let expected = support::closed_stdout(&mut expected);
            let actual = support::closed_stdout(&mut actual);
            assert_eq!(
                actual.status.code(),
                expected.status.code(),
                "{python}: {source}, PYTHONUNBUFFERED={value:?}: {actual:?}",
            );
            let expected = String::from_utf8(expected.stderr).unwrap();
            let actual = String::from_utf8(actual.stderr).unwrap();
            // Tracebacks contain the source path and differ between releases.
            assert_eq!(actual.lines().last(), expected.lines().last());
            assert_eq!(
                actual.contains("Exception ignored"),
                expected.contains("Exception ignored")
            );
        }
    }
}
