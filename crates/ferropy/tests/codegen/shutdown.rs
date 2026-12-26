use std::collections::BTreeSet;

use indoc::{formatdoc, indoc};

use crate::support::Program;
use crate::{differential, native, support};

support::per_release!(
    stdout_precedes_uncaught_error,
    failed_shutdown_flush,
    stdout_reader_closes_after_first_line,
    unbuffered_environment,
);

#[cfg(windows)]
support::per_release!(detached_stdout);

#[cfg(windows)]
fn detached_stdout(python: &str) {
    let dir = support::test_dir();
    for source in [
        "print('hello')\n",
        "print('hello', flush=True)\n",
        "print('x' * 200000)\n",
    ] {
        let program = Program::from(source);
        let checked = differential::check(&dir, &program, python);
        assert!(checked.status.success(), "{checked:?}");
        let rust = support::generated_rust(&dir, program.entry());
        let expected = support::detached_status(
            &differential::cpython_command(python, dir.join(program.entry())),
            python,
        );
        let actual = support::detached_status(&native::native(&dir, &rust, python), python);
        assert_eq!(expected, 0, "{python}: {source}");
        assert_eq!(actual, expected, "{python}: {source}");
    }
}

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
    for source in buffered_sources(python) {
        let program = Program::from(source.as_str());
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

fn buffered_sources(python: &str) -> Vec<String> {
    let sizes = support::stdout(
        support::cpython(python)
            .env_remove("PYTHONUNBUFFERED")
            .args([
                "-c",
                indoc! {"
            import sys
            stream = sys.stdout
            binary = stream.buffer
            print(stream._CHUNK_SIZE, binary.__sizeof__() - type(binary).__basicsize__)
        "},
            ]),
    );
    let sizes: Vec<_> = sizes
        .split_whitespace()
        .map(|size| size.parse::<usize>().unwrap())
        .collect();
    let chunk = sizes[0];
    let boundaries: BTreeSet<_> = sizes
        .into_iter()
        .flat_map(|size| [size - 1, size, size + 1])
        .chain([1_000_000])
        .collect();
    let mut sources = vec![
        "print('hello')\n".to_owned(),
        "print('hello', flush=True)\n".to_owned(),
        indoc! {"
            xs = [1]
            print('before', end='')
            print(xs[5])
        "}
        .to_owned(),
        indoc! {"
            for i in range(200000):
                print(i)
        "}
        .to_owned(),
        formatdoc! {"
            print('a', end='')
            print('x' * {half}, 'y' * {half}, end='')
        ", half = chunk / 2},
        formatdoc! {"
            print('a', end='')
            print(*['x' * {half}, 'y' * {half}], end='')
        ", half = chunk / 2},
        formatdoc! {"
            print('a' * {}, end='')
            print(1 + 2j, end='')
        ", chunk - 1},
    ];
    for size in boundaries {
        sources.push(format!("print('x' * {size})\n"));
        sources.push(format!("print('x' * {size}, end='')\n"));
    }
    sources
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
        for value in [
            None,
            Some(""),
            Some("0"),
            Some("\x0b0"),
            Some("0\x0b"),
            Some("1"),
        ] {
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
