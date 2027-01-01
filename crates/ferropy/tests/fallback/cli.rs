#[cfg(target_os = "macos")]
use std::process::Command;
use std::{ffi::OsStr, fs};

use indoc::indoc;

use crate::support::{self, per_release};

#[cfg(target_os = "linux")]
use super::common::cpython;
use super::common::{HELLO, assert_same, build, native, run, venv};

per_release!(free_threaded:
    rejects_invalid_local_syntax,
    preserves_deferred_import_errors,
    ignores_files_beside_the_binary,
);

per_release!(default:
    reports_only_why_a_build_falls_back,
    rejects_missing_data_when_a_program_compiles_to_rust,
    release_builds_omit_local_paths,
);

#[cfg(unix)]
per_release!(default:
    rebuilds_a_running_binary,
);

#[cfg(target_os = "linux")]
per_release!(default:
    strips_the_host,
);

#[cfg(target_os = "macos")]
per_release!(default:
    signs_the_binary,
);

fn rejects_missing_data_when_a_program_compiles_to_rust(python: &str) {
    let dir = support::test_dir();
    fs::write(dir.join("app.py"), "print(1)\n").unwrap();
    fs::write(dir.join("broken.whl"), "").unwrap();
    for (args, expected) in [
        (
            ["--add-data", "missing.txt=."],
            "cannot read data source missing.txt",
        ),
        (
            ["--data-from-wheel", "missing.whl"],
            "cannot collect package resources from missing.whl",
        ),
        (
            ["--data-from-wheel", "broken.whl"],
            "cannot collect package resources from broken.whl",
        ),
    ] {
        let output = support::ferropy(&dir)
            .args(["build", "--python-version", python, "app.py"])
            .args(args)
            .output()
            .unwrap();
        // The cause's wording depends on the operating system.
        let error = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{error}");
        assert!(error.contains(expected), "{error}");
        assert!(!dir.join(".ferropy").exists());
    }
}

fn release_builds_omit_local_paths(python: &str) {
    let dir = support::test_dir();
    let library = dir.join("library.py");
    fs::write(
        &library,
        "def add(a: int, b: int) -> int:\n    return a + b\n",
    )
    .unwrap();
    fs::write(
        dir.join("strict.py"),
        "from library import add\n\nprint(add(1, 2))\n",
    )
    .unwrap();
    fs::write(
        dir.join("mixed.py"),
        indoc! {"
            from library import add

            def untyped(x):
                return x

            print(untyped(add(1, 2)))
        "},
    )
    .unwrap();
    for (name, entry, args) in [
        ("strict", "strict.py", &["--strict"][..]),
        ("mixed", "mixed.py", &[]),
        ("source", "mixed.py", &["--backend", "source"]),
        ("c", "library.py", &["--c-abi"]),
        ("extension", "library.py", &["--python"]),
    ] {
        let output = dir.join("out").join(name);
        fs::create_dir_all(&output).unwrap();
        let target = if matches!(name, "c" | "extension") {
            output.clone()
        } else {
            output.join(support::exe(name))
        };
        support::stdout(
            support::ferropy(&dir)
                .env_remove("VIRTUAL_ENV")
                .env_remove("CONDA_PREFIX")
                .args(["build", "--python-version", python])
                .args(args)
                .arg("-o")
                .arg(target)
                .arg(entry),
        );
        for file in fs::read_dir(&output).unwrap() {
            let file = file.unwrap().path();
            let mut text = String::from_utf8_lossy(&fs::read(&file).unwrap()).into_owned();
            // The entry of an extension runs under its build path, which its
            // tracebacks name.
            if name == "extension" {
                text = text.replace(library.to_str().unwrap(), "");
            }
            let home = etcetera::home_dir().unwrap();
            for local in [&*dir, &home, &support::target()] {
                let local = local.to_str().unwrap();
                let found = text.find(local).map(|at| {
                    let found: String = text[at..].chars().take(200).collect();
                    found
                });
                assert_eq!(found, None, "{}", file.display());
            }
        }
    }
}

fn ignores_files_beside_the_binary(python: &str) {
    let dir = support::test_dir();
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let probe: &[(&str, &str)] = &[(
        "probe.py",
        indoc! {"
            import os, sqlite3, subprocess, sys
            value = os.environ.get('PYTHONEXECUTABLE')
            expected = sys.argv[-1]
            print(
                sys.path[0] == os.path.dirname(__file__),
                all(path.startswith(sys.prefix) for path in sys.path[1:]),
                value is None if expected == 'unset' else
                value == '' if expected == 'empty' else
                os.path.samefile(value, sys.executable),
                '__PYVENV_LAUNCHER__' not in os.environ,
            )
            if len(sys.argv) == 2:
                print(subprocess.check_output(
                    [sys.executable, 'child', expected], text=True,
                ), end='')
        "},
    )];
    let binary = build(&bin, probe, python);
    let unix_packages = format!("lib/python{python}/site-packages");
    for packages in [unix_packages.as_str(), "Lib/site-packages"] {
        let packages = dir.join(packages);
        fs::create_dir_all(&packages).unwrap();
        fs::write(
            packages.join("planted.pth"),
            "import sys; print('planted')\n",
        )
        .unwrap();
    }
    for venv in [&*dir, &*bin] {
        fs::write(venv.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
    }
    let pth = format!("python{}._pth", python.replace('.', ""));
    for pth in ["probe._pth", pth.as_str()] {
        fs::write(bin.join(pth), "/tmp\n").unwrap();
    }
    let caches = [
        support::cache(),
        #[cfg(target_os = "linux")]
        dir.join("cache:one"),
    ];
    for cache in caches {
        for value in [
            None::<&OsStr>,
            #[cfg(unix)]
            Some(OsStr::new("")),
            #[cfg(unix)]
            Some(binary.as_os_str()),
        ] {
            let mut command = native(&binary);
            command.env_remove("__PYVENV_LAUNCHER__");
            let expected = match value {
                None => {
                    command.env_remove("PYTHONEXECUTABLE");
                    "unset"
                }
                Some(value) => {
                    command.env("PYTHONEXECUTABLE", value);
                    if value.is_empty() { "empty" } else { "binary" }
                }
            };
            #[cfg(unix)]
            command.env("__PYVENV_LAUNCHER__", &binary);
            let output = command
                .arg(expected)
                .env("FERROPY_CACHE_DIR", &cache)
                .env("PYTHONPATH", &*dir)
                .env("PYTHONPLATLIBDIR", "lib64")
                .output()
                .unwrap();
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
                "True True True True\nTrue True True True\n",
                "{python}, {expected}: {}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}

fn reports_only_why_a_build_falls_back(python: &str) {
    let dir = support::test_dir();
    let build = |source: &str| {
        fs::write(dir.join("my app.py"), source).unwrap();
        let output = support::ferropy(&dir)
            .args(["--python-version", python, "my app.py"])
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&output.stderr).into_owned();
        (output.status.success(), error)
    };
    let (succeeded, error) = build(indoc! {"
        def f(x):
            return x
    "});
    assert!(succeeded, "{error}");
    assert!(!error.contains("error"), "{error}");
    assert!(
        error.contains(&format!(
            "warning: the strict gate rejected my app.py, so all 2 of its 2 units run from \
                 source in the embedded CPython interpreter; run `ferropy check --python-version {python} 'my app.py'` for the \
                 reasons. Pass `--strict` to fail instead"
        )),
        "{error}"
    );
    let (succeeded, error) = build(indoc! {"
        def f(x):
            return x
        import test
    "});
    assert!(!succeeded, "{error}");
    assert_eq!(error.matches("error[").count(), 1, "{error}");
}

#[test]
fn strict_invocations_report_the_same_rejection_as_check() {
    let dir = support::test_dir();
    fs::write(dir.join("hello.py"), HELLO).unwrap();
    let report = |args: &[&str]| {
        let output = support::ferropy(&dir)
            .args(args)
            .arg("hello.py")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        assert!(output.stdout.is_empty(), "{args:?}: {output:?}");
        output.stderr
    };
    let check = report(&["check"]);
    assert_eq!(report(&["--strict"]), check);
    assert_eq!(report(&["run", "--strict"]), check);
    assert_eq!(report(&["build", "--lib"]), report(&["check", "--lib"]));
    assert!(!dir.join(".ferropy").exists());
}

// The host drops its symbol table but keeps the dynamic symbols that
// extension modules link against, and still finds its archive.
#[cfg(target_os = "linux")]
fn strips_the_host(python: &str) {
    use object::{Object as _, ObjectSymbol as _};

    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let bytes = fs::read(&binary).unwrap();
    let file = object::File::parse(bytes.as_slice()).unwrap();
    assert!(file.section_by_name(".symtab").is_none(), "{python}");
    let exported = file
        .dynamic_symbols()
        .any(|symbol| symbol.name() == Ok("PyLong_FromLong"));
    assert!(exported, "{python}");
    let native = run(&mut native(&binary));
    assert_same(python, &native, &cpython(python, &dir, "hello.py", &[]));
}

// A build replaces the binary that `ferropy run` is still running, which
// still imports the modules it was built with. Windows cannot replace a
// running executable.
#[cfg(unix)]
fn rebuilds_a_running_binary(python: &str) {
    use std::{
        io::{BufRead as _, BufReader},
        process::Stdio,
    };

    let dir = support::test_dir();
    let waits: &[(&str, &str)] = &[
        (
            "waits.py",
            indoc! {"
                import sys
                print('ready', flush=True)
                sys.stdin.read()
                import later
            "},
        ),
        ("later.py", "print('first')\n"),
    ];
    build(&dir, waits, python);
    // `run` also builds. Keep the same interpreter path as the other
    // builds sharing this target, or it needs a second prelinked object.
    let mut running = support::ferropy(&dir)
        .args(["run", "--python-version", python, "waits.py"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(running.stdout.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line, "ready\n");

    let rebuilt: &[(&str, &str)] = &[
        (
            "waits.py",
            indoc! {"
                def untyped(x):
                    return x

                import later
            "},
        ),
        ("later.py", "print('second')\n"),
    ];
    let output = native(&build(&dir, rebuilt, python)).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "second\n");
    drop(running.stdin.take());
    line.clear();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line, "first\n");
    assert!(running.wait().unwrap().success());
}

const INVALID_LOCAL_PROGRAMS: &[(&str, bool, &str)] = &[
    ("value = )\n", false, "app.py"),
    ("import broken\n", false, "broken.py"),
    ("def untyped(x): return x\n", true, "broken.py"),
    ("import lazy\n", false, "broken.py"),
    (
        indoc! {"
            import lazy
            lazy.load()
        "},
        false,
        "broken.py",
    ),
    (
        indoc! {r#"
            import doctest
            import lazy

            def examples(x):
                """
                >>> import bridge
                """
                return x

            doctest.testmod()
            lazy.load()
        "#},
        false,
        "broken.py",
    ),
    (
        indoc! {r#"
            import doctest
            import lazy

            def examples(x):
                """
                >>> import broken
                """
                return x

            doctest.testmod()
            lazy.load()
        "#},
        false,
        "broken.py",
    ),
    (
        indoc! {r#"
            import doctest
            import lazy

            def examples(x):
                """
                >>> import localbridge
                """
                return x

            doctest.testmod()
            lazy.load()
        "#},
        false,
        "broken.py",
    ),
];

fn rejects_invalid_local_syntax(python: &str) {
    for backend in ["auto", "source"] {
        for &(entry, include, invalid) in INVALID_LOCAL_PROGRAMS {
            let dir = support::test_dir();
            fs::write(dir.join("app.py"), entry).unwrap();
            fs::write(dir.join("broken.py"), "value = )\n").unwrap();
            fs::write(dir.join("localbridge.py"), "import broken\n").unwrap();
            if entry.contains("import lazy") {
                let site = venv(&dir, python);
                fs::write(site.join("bridge.py"), "import localbridge\n").unwrap();
                fs::write(
                    site.join("lazy.py"),
                    indoc! {"
                        def load():
                            __import__('broken')
                            import bridge
                    "},
                )
                .unwrap();
            }
            let mut command = support::ferropy(&dir);
            command.args([
                "build",
                "--python-version",
                python,
                "--backend",
                backend,
                "--output-format",
                "concise",
                "-o",
                "output",
                "app.py",
            ]);
            if include {
                command.args(["--include", "broken"]);
            }
            let output = command.output().unwrap();
            let error = String::from_utf8(output.stderr).unwrap();
            assert_eq!(output.status.code(), Some(1), "{error}");
            assert_eq!(output.stdout.as_slice(), b"");
            insta::allow_duplicates! {
                insta::assert_snapshot!(error.replace(invalid, "invalid.py"), @"
                invalid.py:1:9: error[invalid-syntax] Expected an expression
                invalid.py:1:10: error[invalid-syntax] Expected a statement
                ");
            }
            assert!(!dir.join("output").exists());
            assert!(!dir.join(".ferropy").exists());
        }
    }
}

fn preserves_deferred_import_errors(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    fs::write(
        site.join("lazy.py"),
        indoc! {"
            def load():
                import deferred_broken
        "},
    )
    .unwrap();
    let program = indoc! {r#"
        import doctest

        def untyped(x):
            """
            >>> import broken
            Traceback (most recent call last):
            ...
            SyntaxError: unmatched ')'
            >>> import lazy
            >>> lazy.load()
            Traceback (most recent call last):
            ...
            SyntaxError: unmatched ')'
            """
            import absent
            return x

        print(doctest.testmod().failed)
    "#};
    let binary = build(
        &dir,
        [
            ("app.py", program),
            ("broken.py", "value = )\n"),
            ("deferred_broken.py", "value = )\n"),
        ],
        python,
    );
    let actual = run(&mut native(&binary));
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", &site)
        .arg("app.py"));
    assert_same(python, &actual, &expected);
}

// Signing again, as a distributor does, must keep the appended program.
#[cfg(target_os = "macos")]
fn signs_the_binary(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let codesign = |args: &[&str]| {
        let output = Command::new("codesign")
            .args(args)
            .arg(&binary)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "codesign {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    let verify = ["--verify", "--strict", "--verbose=2"];
    codesign(&verify);
    codesign(&["--force", "--sign", "-"]);
    codesign(&verify);
    let output = run(&mut native(&binary));
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"hello\n");
}
