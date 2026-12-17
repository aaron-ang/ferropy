//! Compare circular imports that pass through function bodies with `CPython`.

use indoc::{formatdoc, indoc};

use super::differential::{assert_translation, compare_program_message, execute, rejected};
use crate::support::{Program, RELEASES};

#[test]
fn function_import_cycle() {
    assert_translation!([
        (
            "input.py",
            indoc! {"
                import a
                import b
                print(b.read(), a.X)
            "}
        ),
        (
            "a.py",
            indoc! {"
                from typing import Final

                import b

                X: Final = 42
                print(b.read())
            "},
        ),
        (
            "b.py",
            indoc! {"
                def read() -> int:
                    import a
                    return a.X
            "},
        ),
    ]);
}

#[test]
fn deferred_first_import() {
    // The deferred edge may be the first one the loader sees.
    assert_translation!([
        (
            "input.py",
            indoc! {"
                import a
                print(a.f())
            "}
        ),
        (
            "a.py",
            indoc! {"
                def f() -> int:
                    import b
                    return b.X
            "}
        ),
        (
            "b.py",
            indoc! {"
                import a
                X = 1
            "}
        ),
    ]);
}

#[test]
fn function_import_cycles_check_partial_names() {
    for read in [
        "import a\n    return a.X",
        "from a import X\n    return X",
        "import a\n    return a.late()",
        "from a import late\n    return late()",
    ] {
        let b = formatdoc! {"
            def read() -> int:
                {read}

            print(read())
        "};
        let files = [
            ("input.py", "import a\n"),
            (
                "a.py",
                indoc! {"
                    from typing import Final

                    import b

                    X: Final = 42


                    def late() -> int:
                        return X
                "},
            ),
            ("b.py", b.as_str()),
        ];
        compare_partial_error(files);
    }
}

#[test]
fn reentrant_reads_check_leading_imports() {
    compare_program_message(
        [
            ("input.py", "import a\n"),
            (
                "a.py",
                indoc! {"
                    def read() -> int:
                        return later.X


                    import b
                    import later
                "},
            ),
            (
                "b.py",
                indoc! {"
                    def f() -> int:
                        import a
                        return a.read()
                    print(f())
                "},
            ),
            ("later.py", "X = 2\n"),
        ],
        "NameError: name 'later' is not defined",
    );
}

#[test]
fn function_import_cycles_in_packages() {
    for read in [
        "import pkg.a as a\n    return a.X",
        "from pkg.a import X\n    return X",
        "import pkg.a\n    return pkg.a.X",
    ] {
        let b = formatdoc! {"
            def read() -> int:
                {read}
            print(read())
        "};
        compare_partial_error([
            ("input.py", "import pkg.a\n"),
            ("pkg/__init__.py", ""),
            (
                "pkg/a.py",
                indoc! {"
                    import b
                    X = 1
                "},
            ),
            ("b.py", b.as_str()),
        ]);
    }
}

fn compare_partial_error(program: impl Into<Program>) {
    let files = program.into();
    for version in RELEASES {
        let (_, python, native) = execute(&files, version);
        assert!(
            !python.status.success() && !native.status.success(),
            "{files:?} on {version}"
        );
        assert_eq!(native.stdout, python.stdout);
        let expected = String::from_utf8(python.stderr).unwrap();
        let actual = String::from_utf8(native.stderr).unwrap();
        assert_eq!(
            Some(actual.trim_end()),
            expected.lines().last(),
            "{files:?} on {version}"
        );
    }
}

#[test]
fn eager_cycle_remains_rejected_when_first_seen_through_a_function() {
    insta::assert_snapshot!(rejected([
        ("input.py", "import a\n"),
        (
            "a.py",
            indoc! {"
                def f() -> int:
                    import b
                    return 1
                import b
            "},
        ),
        ("b.py", "import a\n"),
    ]), @"b.py:1:8: error[import-cycle] import cycle (`a` -> `b` -> `a`) is not supported");
}

#[test]
fn callback_sees_only_the_names_bound_so_far() {
    let callback = (
        "b.py",
        indoc! {"
            def callback() -> int:
                import a
                return a.read()


            print(callback())
        "},
    );
    compare_program_message(
        [
            ("input.py", "import a\n"),
            (
                "a.py",
                indoc! {"
                    def read() -> int:
                        return later()


                    import b


                    def later() -> int:
                        return 1
                "},
            ),
            callback,
        ],
        "NameError: name 'later' is not defined",
    );
    let files = [
        ("input.py", "import a\n"),
        (
            "a.py",
            indoc! {"
                def read() -> int:
                    return first.X


                import first, b
            "},
        ),
        ("first.py", "X = 7\n"),
        callback,
    ];
    let files = Program::from(files);
    for version in RELEASES {
        let (_, python, native) = execute(&files, version);
        assert!(python.status.success(), "{python:?}");
        assert!(native.status.success(), "{native:?}");
        assert_eq!(native.stdout, python.stdout);
    }
}

// A callback can run before a cyclic module defines a function that a
// builtin shares its name with, and then calls the builtin.
#[test]
fn rejects_callbacks_that_can_call_a_shadowed_builtin() {
    insta::assert_snapshot!(rejected([
        ("input.py", "import a\n"),
        (
            "a.py",
            indoc! {"
                def read() -> int:
                    return abs(-3)


                import b


                def abs(x: int) -> int:
                    return 99
            "},
        ),
        (
            "b.py",
            indoc! {"
                def callback() -> int:
                    import a
                    return a.read()


                print(callback())
            "},
        ),
    ]), @"a.py:2:12: error[possibly-unbound] reading `abs`, which shadows a builtin, in a function that can run before the module binds it is not supported");
}
