use std::{env, fs};

use indoc::{formatdoc, indoc};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::support::{self, per_release};

use super::common::{
    assert_same, build, native, other_release, rejected, run, suffix, unpacked, venv,
};

per_release!(free_threaded:
    bundles_installed_packages,
    bundles_quoted_record_paths,
    imports_only_what_runs,
    deferred_imports_preserve_runtime_results,
    deferred_imports_bundle_local_dependencies,
    deferred_encoded_imports_bundle_dependencies,
    unknown_coding_cookie_preserves_runtime_failure,
    preserves_site_packages_order,
);

per_release!(default:
    rejects_packages_left_out,
    builds_past_doctest_imports_left_out,
    rejects_modules_without_source,
    rejects_packages_of_another_release,
    builds_past_doctest_imports_of_another_release,
    rejects_source_it_cannot_read,
    rejects_installed_imports_of_program_modules,
    rejects_eager_imports_also_reached_deferred,
);

const PACKAGE: &[(&str, &str)] = &[(
    "package.py",
    indoc! {r#"
        import importlib.metadata
        import tinypkg
        from tinypkg import core
        import tinyns.a
        from mixed import mod

        def untyped(x):
            return x

        print(tinypkg.greet("world"), untyped(tinypkg.banner()))
        print(core.lazy(), importlib.metadata.version("tinypkg"), tinyns.a.VALUE)
        print(mod.answer(), tinypkg.extra(), tinypkg.beside())
    "#},
)];

// An import of a standard library package the archive leaves out, by the
// program or an installed module, fails the build instead of the program.
fn rejects_packages_left_out(python: &str) {
    let dir = support::test_dir();
    fs::write(dir.join("gui.py"), "import tkinter\n").unwrap();
    let output = support::ferropy(&dir)
        .args(["build", "--python-version", python, "gui.py"])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{error}");
    assert!(
        error.contains(
            "importing `tkinter` in a program that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );

    let (_, build) = rejected(
        &dir,
        "function",
        python,
        python,
        "def g():\n    import tkinter",
    );
    let error = build();
    assert!(
        error.contains(
            "importing `tkinter` in a program that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );

    let (site, build) = rejected(&dir, "installed", python, python, "import gui");
    fs::write(site.join("gui.py"), "import tkinter\n").unwrap();
    let error = build();
    assert!(
        error.contains(
            "importing `gui`, which imports `tkinter`, in a program that runs in the embedded \
             interpreter is not supported"
        ),
        "{error}"
    );
}

// A doctest example runs only when `doctest` runs it, so an example that
// imports a package the archive leaves out, directly or through an installed
// module or a module of the program's own that imports either, builds and
// fails only that example.
fn builds_past_doctest_imports_left_out(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    fs::write(site.join("gui.py"), "import tkinter\n").unwrap();
    fs::write(dir.join("widgets.py"), "import gui\n").unwrap();
    fs::write(dir.join("helpers.py"), "import turtle\n").unwrap();
    let program = indoc! {r#"
        import doctest


        def untyped(x):
            """
            >>> import tkinter
            >>> import gui
            >>> import widgets
            >>> import helpers
            """
            return x


        print(untyped(1))
    "#};
    build(&dir, [("app.py", program)], python);
}

// A program runs the installed distributions it imports, and only those, as
// CPython runs them from site-packages.
fn bundles_installed_packages(python: &str) {
    let dir = support::test_dir();
    venv(&dir, python);
    let binary = build(&dir, PACKAGE, python);
    let cache = dir.join("cache");
    let native = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", support::fixture("packages/site"))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(PACKAGE[0].0));
    assert_same(python, &native, &expected);
    let [(_, archived)] = &unpacked(&cache)[..] else {
        panic!("{python}: the binary unpacks into more than one directory");
    };
    for entry in [
        "ferropy-licenses/tinypkg/LICENSE",
        "ferropy-licenses/tinydep/LICENSE",
        &format!("program/mixed/mod{}", suffix("3.10")),
    ] {
        assert!(archived.iter().any(|name| name == entry), "{entry}");
    }
    for entry in ["program/unused.py", "program/tinyns/b.py"] {
        assert!(!archived.iter().any(|name| name == entry), "{entry}");
    }
}

fn bundles_quoted_record_paths(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    let mut names = vec!["a,b.txt"];
    if cfg!(unix) {
        names.extend(["a\"b.txt", "a\nb.txt"]);
    }
    let record = fs::OpenOptions::new()
        .append(true)
        .open(site.join("tinypkg-1.0.dist-info/RECORD"))
        .unwrap();
    let mut writer = csv::Writer::from_writer(record);
    for (index, name) in names.iter().enumerate() {
        fs::write(site.join("tinypkg").join(name), format!("data {index}")).unwrap();
        writer
            .write_record([format!("tinypkg/{name}"), String::new(), String::new()])
            .unwrap();
    }
    writer.flush().unwrap();
    let program = formatdoc! {"
        from importlib.resources import files
        import tinypkg

        for name in {names:?}:
            print(files(tinypkg).joinpath(name).read_text())
    "};
    let binary = build(&dir, [("app.py", program.as_str())], python);
    let native = run(&mut native(&binary));
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", &site)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg("app.py"));
    assert_same(python, &native, &expected);
}

// An import that runs only for type checkers, or only when a function of an
// installed module is called, needs no module the archive can serve until
// it runs: here a compiled extension module for another release, one that
// cannot load and a standard library package the archive leaves out.
// Installed source that such an import reaches is bundled.
fn imports_only_what_runs(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    for name in [
        format!("fastext{}", suffix("3.10")),
        format!("brokenext{}", suffix(python)),
    ] {
        fs::write(site.join(name), b"\x7fgarbage").unwrap();
    }
    fs::write(site.join("heavy.py"), "import fastext, brokenext\n").unwrap();
    fs::write(
        site.join("lazylib.py"),
        indoc! {"
            import typing

            if typing.TYPE_CHECKING:
                import fastext

            def speed():
                import heavy, tkinter
                return heavy.fastext.run()

            def answer():
                return 42
        "},
    )
    .unwrap();
    let program: &[(&str, &str)] = &[(
        "lazy.py",
        indoc! {"
            import typing

            import lazylib

            if typing.TYPE_CHECKING:
                import fastext

            class Tool:
                def speed(self):
                    import lazylib
                    return lazylib.speed()

            def untyped(x):
                return x

            print(untyped(lazylib.answer()))
        "},
    )];
    let binary = build(&dir, program, python);
    let cache = dir.join("cache");
    let native = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", &site)
        .arg(program[0].0));
    assert_same(python, &native, &expected);
    let [(_, archived)] = &unpacked(&cache)[..] else {
        panic!("{python}: the binary unpacks into more than one directory");
    };
    assert!(archived.iter().any(|name| name == "program/heavy.py"));
}

fn deferred_imports_preserve_runtime_results(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    fs::write(site.join("latin.py"), b"# coding: latin-1\nNAME = '\xe9'\n").unwrap();
    fs::write(site.join("bridge.py"), "import shadowed\n").unwrap();
    fs::write(
        dir.join("shadowed.py"),
        "raise ImportError('unavailable')\n",
    )
    .unwrap();
    fs::write(
        site.join("lazy.py"),
        indoc! {"
            def load():
                import latin
                print(ord(latin.NAME))
                try:
                    import bridge
                except ImportError:
                    print('failed')
        "},
    )
    .unwrap();
    let program = indoc! {r#"
        import doctest

        def examples(x):
            """
            >>> import latin
            >>> print(ord(latin.NAME))
            233
            >>> try:
            ...     import bridge
            ... except ImportError:
            ...     print('failed')
            failed
            """
            return x

        print(doctest.testmod().failed)
    "#};
    for (name, source, output) in [
        (
            "function.py",
            indoc! {"
                import lazy
                lazy.load()
            "},
            "233\nfailed\n",
        ),
        ("examples.py", program, "0\n"),
    ] {
        let binary = build(&dir, [(name, source)], python);
        let actual = run(&mut native(&binary));
        let expected = run(support::cpython(python)
            .current_dir(&dir)
            .env("PYTHONPATH", &site)
            .arg(name));
        assert_same(python, &actual, &expected);
        assert_eq!(
            String::from_utf8_lossy(&actual.stdout),
            support::text_mode(output)
        );
    }
}

fn deferred_imports_bundle_local_dependencies(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    fs::write(
        site.join("bridge.py"),
        indoc! {"
            import shadowed
            import fractions
            from localpkg import extra
        "},
    )
    .unwrap();
    fs::write(site.join("localdep.py"), "VALUE = 7\n").unwrap();
    fs::write(dir.join("fractions.py"), "VALUE = 11\n").unwrap();
    fs::create_dir(dir.join("localpkg")).unwrap();
    fs::write(dir.join("localpkg/__init__.py"), "VALUE = 0\n").unwrap();
    fs::write(dir.join("localpkg/extra.py"), "VALUE = 13\n").unwrap();
    fs::write(dir.join("shadowed.py"), "from localhelper import VALUE\n").unwrap();
    fs::write(dir.join("localhelper.py"), "from localdep import VALUE\n").unwrap();
    fs::write(
        site.join("lazy.py"),
        indoc! {"
            def load():
                import bridge
                return bridge.shadowed.VALUE + bridge.fractions.VALUE + bridge.extra.VALUE
        "},
    )
    .unwrap();
    let binary = build(
        &dir,
        [(
            "app.py",
            indoc! {"
                import localpkg
                import lazy
                print(localpkg.VALUE + lazy.load())
            "},
        )],
        python,
    );
    let actual = run(&mut native(&binary));
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", &site)
        .arg("app.py"));
    assert_same(python, &actual, &expected);
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        support::text_mode("31\n")
    );
}

fn deferred_encoded_imports_bundle_dependencies(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    let source = indoc! {b"
        # coding: latin-1
        from encodeddep import VALUE
        NAME = '\xe9'
    "};
    fs::write(site.join("latin.py"), source).unwrap();
    fs::write(site.join("encodeddep.py"), "from transitive import VALUE\n").unwrap();
    fs::write(site.join("transitive.py"), "VALUE = 7\n").unwrap();
    fs::create_dir(site.join("encodeddep-1.0.dist-info")).unwrap();
    fs::write(
        site.join("encodeddep-1.0.dist-info/METADATA"),
        "Metadata-Version: 2.1\nName: encodeddep\nVersion: 1.0\n",
    )
    .unwrap();
    fs::write(
        site.join("encodeddep-1.0.dist-info/RECORD"),
        "encodeddep.py,,\nencodeddep-1.0.dist-info/METADATA,,\nencodeddep-1.0.dist-info/RECORD,,\n",
    )
    .unwrap();
    fs::write(
        site.join("lazy.py"),
        indoc! {"
            def load():
                import importlib.metadata
                import latin
                print(ord(latin.NAME), latin.VALUE, importlib.metadata.version('encodeddep'))
        "},
    )
    .unwrap();
    let binary = build(
        &dir,
        [(
            "app.py",
            indoc! {"
                import lazy
                lazy.load()
            "},
        )],
        python,
    );
    let cache = dir.join("cache");
    let actual = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", &site)
        .arg("app.py"));
    assert_same(python, &actual, &expected);
    assert_eq!(
        String::from_utf8_lossy(&actual.stdout),
        support::text_mode("233 7 1.0\n")
    );
    let [(root, _)] = &unpacked(&cache)[..] else {
        panic!("{python}: expected one unpacked program");
    };
    assert_eq!(fs::read(root.join("program/latin.py")).unwrap(), source);
}

fn unknown_coding_cookie_preserves_runtime_failure(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    let source = fs::read(site.join("unknown_cookie.py")).unwrap();
    let program = [(
        "app.py",
        indoc! {"
            import sys
            import ascii_cookie

            def load():
                import unknown_cookie

            if len(sys.argv) > 1:
                load()
            else:
                print(ascii_cookie.VALUE)
        "},
    )];
    let binary = build(&dir, program, python);
    let cache = dir.join("cache");
    for args in [&[][..], &["load"][..]] {
        let actual = run(native(&binary).env("FERROPY_CACHE_DIR", &cache).args(args));
        let expected = run(support::cpython(python)
            .current_dir(&dir)
            .env("PYTHONPATH", &site)
            .arg(program[0].0)
            .args(args));
        assert_same(python, &actual, &expected);
        if args.is_empty() {
            assert!(actual.status.success());
            assert_eq!(actual.stdout, support::text_mode("unused\n").as_bytes());
        } else {
            // Tracebacks name the original and unpacked source paths.
            assert!(
                String::from_utf8_lossy(&actual.stderr)
                    .contains("SyntaxError: unknown encoding: ferropy-unknown-encoding"),
                "{actual:?}"
            );
        }
    }
    let [(root, archived)] = &unpacked(&cache)[..] else {
        panic!("{python}: expected one unpacked program");
    };
    assert_eq!(
        fs::read(root.join("program/unknown_cookie.py")).unwrap(),
        source
    );
    assert!(
        !archived
            .iter()
            .any(|name| name == "program/cookie_dependency.py"),
        "{python}: followed imports in malformed source: {archived:?}"
    );
}

// An import of a module with no Python source to run, as a compiled
// extension, bytecode or a zip archive provides, fails the build.
fn rejects_modules_without_source(python: &str) {
    let dir = support::test_dir();
    let (site, build) = rejected(&dir, "compiled", python, python, "import fastpkg");
    fs::create_dir_all(site.join("fastpkg")).unwrap();
    fs::write(
        site.join("fastpkg/__init__.py"),
        "from ._speedups import run\n",
    )
    .unwrap();
    let other = format!("_speedups{}", suffix("3.10"));
    fs::write(site.join("fastpkg").join(&other), "").unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fastpkg`, which needs `{other}`, a compiled extension module for \
             another Python release or platform, in a program that runs in the embedded \
             interpreter is not supported"
        )),
        "{error}"
    );

    // The program's own imports in functions must be served too.
    let (site, build) = rejected(
        &dir,
        "function",
        python,
        python,
        "def g():\n    import fastpkg",
    );
    fs::create_dir_all(site.join("fastpkg")).unwrap();
    fs::write(
        site.join("fastpkg/__init__.py"),
        "from ._speedups import run\n",
    )
    .unwrap();
    fs::write(site.join("fastpkg").join(&other), "").unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fastpkg`, which needs `{other}`, a compiled extension module for \
             another Python release or platform, in a program that runs in the embedded \
             interpreter is not supported"
        )),
        "{error}"
    );

    // A module that one installed module imports in a function and another
    // imports as it runs is needed.
    let (site, build) = rejected(&dir, "eager", python, python, "import wrap, eager");
    fs::write(site.join("wrap.py"), "def f():\n    import fastext\n").unwrap();
    fs::write(site.join("eager.py"), "import fastext\n").unwrap();
    let other = format!("fastext{}", suffix("3.10"));
    fs::write(site.join(&other), "").unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `eager`, which needs `{other}`, a compiled extension module for another \
             Python release or platform, in a program that runs in the embedded interpreter is \
             not supported"
        )),
        "{error}"
    );

    let (site, build) = rejected(&dir, "bytecode", python, python, "import oldbyte");
    fs::write(site.join("oldbyte.pyc"), "").unwrap();
    let error = build();
    assert!(
        error.contains(
            "importing `oldbyte`, which needs the module `oldbyte` that is installed only as \
             bytecode, in a program that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );

    let (site, build) = rejected(&dir, "archive", python, python, "import oldpkg");
    // Archives are recognized by their content, whatever their names.
    let mut egg = ZipWriter::new(fs::File::create(site.join("old.data")).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    egg.start_file("oldpkg/__init__.py", options).unwrap();
    egg.finish().unwrap();
    fs::write(site.join("notes.txt"), "oldpkg\n").unwrap();
    fs::write(
        site.join("old.pth"),
        indoc! {"
            notes.txt
            old.data
        "},
    )
    .unwrap();
    let error = build();
    assert!(
        error.contains(
            "importing `oldpkg`, which needs the module `oldpkg` that is installed in the \
             archive `"
        ) && error.contains(
            "old.data`, in a program that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );
}

// Packages installed for another Python release fail the build.
fn rejects_packages_of_another_release(python: &str) {
    let dir = support::test_dir();
    let other = other_release(python);
    let (_, build) = rejected(&dir, "release", other, python, "import tinypkg");
    let error = build();
    assert!(
        error.contains("importing `tinypkg` from the Python environment at ")
            && error.contains(&format!(
                ", which has Python {other}, in a program that targets Python {python} is not \
                 supported"
            )),
        "{error}"
    );
}

// Packages installed for another Python release that only doctest examples
// import, directly or through a module of the program's own, fail only those
// examples.
fn builds_past_doctest_imports_of_another_release(python: &str) {
    let dir = support::test_dir();
    let other = other_release(python);
    venv(&dir, other);
    fs::write(dir.join("helpers.py"), "import mixed\n").unwrap();
    let program = indoc! {r#"
        import doctest


        def untyped(x):
            """
            >>> import tinypkg
            >>> import helpers
            """
            return x


        print(untyped(1))
    "#};
    build(&dir, [("app.py", program)], python);
}

// Installed source that CPython would read differently fails the build.
fn rejects_source_it_cannot_read(python: &str) {
    let dir = support::test_dir();
    let (site, build) = rejected(&dir, "encoding", python, python, "import latin");
    fs::write(site.join("latin.py"), b"# coding: latin-1\nNAME = '\xe9'\n").unwrap();
    let error = build();
    assert!(
        error.contains(
            "importing `latin`, which runs `latin` from source that declares the `latin-1` \
             encoding, in a program that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );
}

// An installed module that imports a module from the program's directory
// fails the build.
fn rejects_installed_imports_of_program_modules(python: &str) {
    let dir = support::test_dir();
    let (site, build) = rejected(&dir, "shadowed", python, python, "import tinypkg");
    fs::write(site.join("tinypkg/__init__.py"), "import tinydep\n").unwrap();
    fs::write(dir.join("shadowed/tinydep.py"), "").unwrap();
    let error = build();
    assert!(
        error.contains(
            "importing `tinypkg`, which imports `tinydep` from the program's directory, in a \
             program that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );

    // ty's runtime mode never resolves `typing_extensions` to the program's
    // directory, which comes first on `sys.path`.
    let (site, build) = rejected(&dir, "typing", python, python, "import lib2");
    fs::write(site.join("lib2.py"), "import typing_extensions\n").unwrap();
    fs::write(dir.join("typing/typing_extensions.py"), "").unwrap();
    let error = build();
    assert!(
        error.contains(
            "importing `lib2`, which imports `typing_extensions` from the program's directory"
        ),
        "{error}"
    );
}

fn rejects_eager_imports_also_reached_deferred(python: &str) {
    for (name, fragment) in [
        (
            "latin",
            "which runs `latin` from source that declares the `latin-1` encoding",
        ),
        (
            "bridge",
            "which imports `shadowed` from the program's directory",
        ),
    ] {
        let dir = support::test_dir();
        let (site, build) = rejected(&dir, "eager", python, python, "import eager");
        fs::write(site.join("latin.py"), b"# coding: latin-1\nNAME = '\xe9'\n").unwrap();
        fs::write(site.join("bridge.py"), "import shadowed\n").unwrap();
        fs::write(dir.join("eager/shadowed.py"), "").unwrap();
        fs::write(
            site.join("eager.py"),
            formatdoc! {"
                def load():
                    import {name}

                import {name}
            "},
        )
        .unwrap();
        let error = build();
        assert!(error.contains(fragment), "{error}");
    }
}

fn preserves_site_packages_order(python: &str) {
    let dir = support::test_dir();
    let early = venv(&dir, python);
    let base = dir.join("base");
    let home = if cfg!(windows) {
        base.clone()
    } else {
        base.join("bin")
    };
    let late = if cfg!(windows) {
        base.join("Lib/site-packages")
    } else {
        base.join(format!("lib/python{python}/site-packages"))
    };
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(late.join("trigger-1.dist-info")).unwrap();
    fs::create_dir_all(late.join("pkg")).unwrap();
    fs::create_dir_all(early.join("pkg")).unwrap();
    fs::create_dir_all(early.join("ns")).unwrap();
    fs::create_dir_all(late.join("ns")).unwrap();
    fs::write(early.join("ns/first.py"), "VALUE = 20\n").unwrap();
    fs::write(late.join("ns/second.py"), "VALUE = 22\n").unwrap();
    fs::write(early.join("mod.py"), "VALUE = 42\n").unwrap();
    fs::write(early.join("pkg/__init__.py"), "").unwrap();
    fs::write(
        late.join("trigger.py"),
        indoc! {"
        VALUE = 1

        def extra():
            try:
                import pkg.extra
            except ImportError:
                return 'hidden'
            return 'visible'
    "},
    )
    .unwrap();
    fs::write(late.join("pkg/extra.py"), "VALUE = 99\n").unwrap();
    let extension = format!("mod{}", suffix(python));
    fs::write(
        late.join(&extension),
        b"invalid extension must remain shadowed",
    )
    .unwrap();
    fs::write(
        late.join("trigger-1.dist-info/RECORD"),
        format!("trigger.py,,\n{extension},,\npkg/extra.py,,\nns/second.py,,\n"),
    )
    .unwrap();
    fs::write(
        dir.join(".venv/pyvenv.cfg"),
        formatdoc! {"
        home = {}
        version = {}.0
        include-system-site-packages = true
    ", home.display(), python.trim_end_matches('t')},
    )
    .unwrap();
    let source = indoc! {"
        import trigger
        import mod
        import ns.first
        import ns.second
        print(trigger.VALUE, mod.VALUE)
        print(ns.first.VALUE + ns.second.VALUE)
        print(trigger.extra())
    "};
    let binary = build(&dir, source, python);
    let actual = run(&mut native(&binary));
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", env::join_paths([&early, &late]).unwrap())
        .arg("input.py"));
    assert_same(python, &actual, &expected);
}
