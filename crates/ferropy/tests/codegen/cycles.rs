//! Compare circular imports that pass through function bodies with `CPython`.

use indoc::indoc;

use super::differential::{compare_program_message, execute_program, reject_program, translation};
use crate::support::{Program, RELEASES};

#[test]
fn function_import_cycles_initialize_once() {
    insta::assert_snapshot!(
        "function_import_cycle",
        translation([
            ("input.py", "import a\nimport b\nprint(b.read(), a.X)\n"),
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
        ])
    );
    // The deferred edge may be the first one the loader sees.
    insta::assert_snapshot!(
        "deferred_first_import",
        translation([
            ("input.py", "import a\nprint(a.f())\n"),
            ("a.py", "def f() -> int:\n    import b\n    return b.X\n"),
            ("b.py", "import a\nX = 1\n"),
        ])
    );
}

#[test]
fn function_import_cycles_check_partial_names() {
    for read in [
        "import a\n    return a.X",
        "from a import X\n    return X",
        "import a\n    return a.late()",
        "from a import late\n    return late()",
    ] {
        let b = format!("def read() -> int:\n    {read}\n\nprint(read())\n");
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
                "def f() -> int:\n    import a\n    return a.read()\nprint(f())\n",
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
        let b = format!("def read() -> int:\n    {read}\nprint(read())\n");
        compare_partial_error([
            ("input.py", "import pkg.a\n"),
            ("pkg/__init__.py", ""),
            ("pkg/a.py", "import b\nX = 1\n"),
            ("b.py", b.as_str()),
        ]);
    }
}

fn compare_partial_error(program: impl Into<Program>) {
    let files = program.into();
    for version in RELEASES {
        let (_, python, native) = execute_program(&files, version);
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
    let errors = reject_program([
        ("input.py", "import a\n"),
        (
            "a.py",
            "def f() -> int:\n    import b\n    return 1\nimport b\n",
        ),
        ("b.py", "import a\n"),
    ]);
    assert!(errors.contains("error[import-cycle]"), "{errors}");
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
        let (_, python, native) = execute_program(&files, version);
        assert!(python.status.success(), "{python:?}");
        assert!(native.status.success(), "{native:?}");
        assert_eq!(native.stdout, python.stdout);
    }
}
