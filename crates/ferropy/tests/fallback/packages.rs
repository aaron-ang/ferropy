use std::{
    env, fs,
    io::Write as _,
    path::{Path, PathBuf},
    process::Output,
};

use indoc::{formatdoc, indoc};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use crate::support::{self, per_release};

use super::common::{
    START_METHODS, assert_same, build, native, other_release, rejected, run, suffix, try_build,
    try_build_with, unpacked, venv,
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
    spans_site_packages,
);

per_release!(default:
    bundles_the_metadata_of_its_own_project,
    warns_of_a_missing_project_where_metadata_is_read,
    rejects_packages_left_out,
    builds_past_doctest_imports_left_out,
    rejects_modules_without_source,
    rejects_unsupported_modules_first_on_the_path,
    bundles_source_first_on_the_path,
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
    fs::write(dir.join("gui.py"), "import test\n").unwrap();
    let output = support::ferropy(&dir)
        .args(["build", "--python-version", python, "gui.py"])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{error}");
    assert!(
        error.contains(
            "importing `test` in a program that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );

    let (_, build) = rejected(
        &dir,
        "function",
        python,
        python,
        "def g():\n    import test",
    );
    let error = build();
    assert!(
        error.contains(
            "importing `test` in a program that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );

    let (site, build) = rejected(&dir, "installed", python, python, "import gui");
    fs::write(site.join("gui.py"), "import test\n").unwrap();
    let error = build();
    assert!(
        error.contains(
            "importing `gui`, which imports `test`, in a program that runs in the embedded \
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
    fs::write(site.join("gui.py"), "import test\n").unwrap();
    fs::write(dir.join("widgets.py"), "import gui\n").unwrap();
    fs::write(dir.join("helpers.py"), "import test.support\n").unwrap();
    let program = indoc! {r#"
        import doctest


        def untyped(x):
            """
            >>> import test
            >>> import gui
            >>> import widgets
            >>> import helpers
            """
            return x


        print(untyped(1))
    "#};
    build(&dir, [("app.py", program)], python);
}

// Only a program that can read metadata, itself or through a bundled package,
// misses that of its project.
fn warns_of_a_missing_project_where_metadata_is_read(python: &str) {
    for (program, package, warns) in [
        ("import reader", "", false),
        ("import importlib, reader", "import json", false),
        ("from importlib import metadata", "", true),
        (
            "import reader",
            "def read():\n    import importlib.metadata",
            true,
        ),
        (
            "import reader",
            "try:\n    import importlib_metadata\nexcept ImportError:\n    pass",
            true,
        ),
        ("def read():\n    import pkg_resources", "", true),
    ] {
        let dir = support::test_dir();
        let site = venv(&dir, python);
        fs::write(dir.join("pyproject.toml"), "[project]\nname = \"tool\"\n").unwrap();
        fs::write(site.join("reader.py"), package).unwrap();
        let (_, warning) = try_build_with(
            &dir,
            [("app.py", program)],
            python,
            &["--backend", "source"],
            &[],
        )
        .unwrap();
        assert_eq!(
            warning.contains("project `tool` is not installed"),
            warns,
            "{program}: {package}: {warning}"
        );
    }
}

// A program reads the metadata of its own project, which an editable install
// puts in the environment without its modules, and the build warns while the
// project is not installed. Older wheels keep the dot of the name, whose first
// part may be a module of the program. No file in the binary names the directory
// that the project or a dependency was installed from.
fn bundles_the_metadata_of_its_own_project(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    fs::write(
        dir.join("pyproject.toml"),
        "[project]\nname = \"My.Tool\"\n",
    )
    .unwrap();
    let program: &[(&str, &str)] = &[
        (
            "src/tool.py",
            indoc! {r#"
            import importlib.metadata

            def untyped(x):
                return x

            import dep, my
            [plugin] = importlib.metadata.entry_points(group="tool.plugins")
            print(untyped(importlib.metadata.version("my-tool")), plugin.name)
        "#},
        ),
        ("src/my.py", ""),
    ];
    let source = "/home/builder/private";
    let url = format!(r#"{{"url": "file://{source}", "dir_info": {{"editable": true}}}}"#);
    let dependency = site.join("dep-1.0.dist-info");
    fs::create_dir(&dependency).unwrap();
    for (path, text) in [
        (site.join("dep.py"), String::new()),
        (
            dependency.join("METADATA"),
            format!("Name: dep\nVersion: 1.0\nRequires-Dist: other @ file://{source}/other\n"),
        ),
        (dependency.join("direct_url.json"), url.clone()),
        (
            dependency.join("RECORD"),
            format!(
                "dep.py,,\ndep-1.0.dist-info/METADATA,,\n\
                 dep-1.0.dist-info/direct_url.json,,\n{source}/bin/dep,,\n"
            ),
        ),
    ] {
        fs::write(path, text).unwrap();
    }
    // Windows may still hold a binary that just ran, so each has its own name.
    let build = |name| {
        let binary = support::exe(name);
        let args = ["--backend", "source", "-o", &binary];
        let (_, warning) = try_build_with(&dir, program, python, &args, &[]).unwrap();
        (dir.join(binary), warning)
    };
    let missing = "warning: the program's project `my-tool` is not installed, so the binary \
                   lacks the metadata that `importlib.metadata` reads\n";
    let (_, warning) = build("missing");
    assert!(warning.replace("\r\n", "\n").contains(missing), "{warning}");

    let info = site.join("my.tool-1.5.dist-info");
    fs::create_dir(&info).unwrap();
    for (name, text) in [
        (
            "METADATA",
            "Metadata-Version: 2.1\nName: My.Tool\nVersion: 1.5\n",
        ),
        ("entry_points.txt", "[tool.plugins]\nfirst = tool:untyped\n"),
        (
            "RECORD",
            "my_tool.pth,,\nmy.tool-1.5.dist-info/METADATA,,\n\
             my.tool-1.5.dist-info/direct_url.json,,\n\
             my.tool-1.5.dist-info/entry_points.txt,,\nmy.tool-1.5.dist-info/RECORD,,\n",
        ),
        ("direct_url.json", &url),
    ] {
        fs::write(info.join(name), text).unwrap();
    }
    fs::write(site.join("my_tool.pth"), source).unwrap();
    // Some system packages leave out `RECORD`.
    for name in ["recorded", "unrecorded"] {
        if name == "unrecorded" {
            fs::remove_file(info.join("RECORD")).unwrap();
        }
        let (binary, warning) = build(name);
        assert!(!warning.contains("is not installed"), "{warning}");
        let cache = dir.join(format!("cache-{name}"));
        assert_eq!(
            support::stdout(native(&binary).env("FERROPY_CACHE_DIR", &cache)).trim_end(),
            "1.5 first"
        );
        let [(directory, files)] = &unpacked(&cache)[..] else {
            panic!("{python}: the binary unpacks more than one program");
        };
        assert!(
            files
                .iter()
                .any(|file| file.ends_with("dep-1.0.dist-info/METADATA"))
        );
        for file in files {
            let contents = fs::read(directory.join(file)).unwrap();
            assert!(
                !String::from_utf8_lossy(&contents).contains(source),
                "{file}"
            );
        }
    }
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
        &format!("site/0/mixed/mod{}", suffix("3.10")),
    ] {
        assert!(archived.iter().any(|name| name == entry), "{entry}");
    }
    for entry in ["site/0/unused.py", "site/0/tinyns/b.py"] {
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
                import heavy, test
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
    assert!(archived.iter().any(|name| name == "site/0/heavy.py"));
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
    assert_eq!(fs::read(root.join("site/0/latin.py")).unwrap(), source);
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
        fs::read(root.join("site/0/unknown_cookie.py")).unwrap(),
        source
    );
    assert!(
        !archived
            .iter()
            .any(|name| name == "site/0/cookie_dependency.py"),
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

fn archive(path: &Path, files: &[(&str, &str)]) {
    let mut archive = ZipWriter::new(fs::File::create(path).unwrap());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, source) in files {
        archive.start_file(*name, options).unwrap();
        archive.write_all(source.as_bytes()).unwrap();
    }
    archive.finish().unwrap();
}

// Write the bytecode of a module whose `ORIGIN` is `origin` to `path`.
fn bytecode(python: &str, path: &Path, origin: &str) {
    let source = path.with_extension("source");
    fs::write(&source, format!("ORIGIN = '{origin}'\n")).unwrap();
    support::stdout(
        support::cpython(python)
            .args([
                "-c",
                "import py_compile, sys; py_compile.compile(*sys.argv[1:])",
            ])
            .args([&source, path]),
    );
    fs::remove_file(source).unwrap();
}

// A virtual environment for `python` in `dir` that also sees the
// site-packages of its base installation, and both directories in the order
// of `sys.path`.
fn layered_venv(dir: &Path, python: &str) -> [PathBuf; 2] {
    let early = venv(dir, python);
    let base = dir.join("base");
    let (home, late) = if cfg!(windows) {
        (base.clone(), base.join("Lib/site-packages"))
    } else {
        (
            base.join("bin"),
            base.join(format!("lib/python{python}/site-packages")),
        )
    };
    fs::create_dir_all(&home).unwrap();
    fs::create_dir_all(&late).unwrap();
    fs::write(
        dir.join(".venv/pyvenv.cfg"),
        formatdoc! {"
            home = {}
            version = {}.0
            include-system-site-packages = true
        ", home.display(), python.trim_end_matches('t')},
    )
    .unwrap();
    [early, late]
}

// Run `app.py` in `dir` on CPython, with `sites` on `sys.path` as `site` adds
// them, which processes their `.pth` files.
fn with_sites(python: &str, dir: &Path, sites: &[PathBuf]) -> Output {
    let run_app = indoc! {"
        import runpy, site, sys
        for directory in sys.argv[1:]:
            site.addsitedir(directory)
        runpy.run_path('app.py', run_name='__main__')
    "};
    run(support::cpython(python)
        .current_dir(dir)
        .args(["-c", run_app])
        .args(sites))
}

const ORIGIN: &str = indoc! {"
    import mod

    def untyped(x):
        return x

    print(untyped(mod.ORIGIN))
"};

// A module that the binary cannot run fails the build when the interpreter
// finds it first, even if a later entry of `sys.path` has its source.
fn rejects_unsupported_modules_first_on_the_path(python: &str) {
    type Install = fn(&str, &Path, &[PathBuf; 2]);
    let cases: [(&str, Install, &str); 7] = [
        (
            "archive",
            |_, _, [early, late]| {
                archive(
                    &early.join("mod.zip"),
                    &[("mod.py", "ORIGIN = 'archive'\n")],
                );
                fs::write(early.join("mod.pth"), "mod.zip\n").unwrap();
                fs::write(late.join("mod.py"), "ORIGIN = 'late'\n").unwrap();
            },
            "installed in the archive",
        ),
        (
            "archive",
            |_, dir, [early, _]| {
                let lib = dir.join("lib");
                fs::create_dir(&lib).unwrap();
                fs::create_dir(early.join("mod")).unwrap();
                fs::write(lib.join("mod.py"), "ORIGIN = 'lib'\n").unwrap();
                archive(
                    &early.join("mod.zip"),
                    &[("mod.py", "ORIGIN = 'archive'\n")],
                );
                fs::write(
                    early.join("mod.pth"),
                    format!("mod.zip\n{}\n", lib.display()),
                )
                .unwrap();
            },
            "installed in the archive",
        ),
        (
            "program",
            |python, dir, [early, _]| {
                bytecode(python, &dir.join("mod.pyc"), "program");
                fs::write(early.join("mod.py"), "ORIGIN = 'early'\n").unwrap();
            },
            "only as bytecode",
        ),
        (
            "program",
            |python, dir, [early, _]| {
                fs::create_dir(dir.join("mod")).unwrap();
                bytecode(python, &dir.join("mod/__init__.pyc"), "program");
                fs::write(early.join("mod.py"), "ORIGIN = 'early'\n").unwrap();
            },
            "only as bytecode",
        ),
        (
            "package",
            |python, dir, _| {
                fs::create_dir(dir.join("mod")).unwrap();
                bytecode(python, &dir.join("mod/__init__.pyc"), "package");
                fs::write(dir.join("mod.py"), "ORIGIN = 'module'\n").unwrap();
            },
            "only as bytecode",
        ),
        (
            "early",
            |python, _, [early, late]| {
                bytecode(python, &early.join("mod.pyc"), "early");
                fs::write(late.join("mod.py"), "ORIGIN = 'late'\n").unwrap();
            },
            "only as bytecode",
        ),
        // CPython reaches the extension module, which is no shared library,
        // rather than the archive.
        (
            "",
            |python, _, [early, _]| {
                fs::write(early.join(format!("mod{}", suffix(python))), "").unwrap();
                archive(
                    &early.join("mod.zip"),
                    &[("mod.py", "ORIGIN = 'archive'\n")],
                );
                fs::write(early.join("mod.pth"), "mod.zip\n").unwrap();
            },
            "which has an extension module's name but is no shared library",
        ),
    ];
    for (origin, install, reason) in cases {
        let dir = support::test_dir();
        let sites = layered_venv(&dir, python);
        install(python, &dir, &sites);
        fs::write(dir.join("app.py"), ORIGIN).unwrap();
        let cpython = with_sites(python, &dir, &sites);
        assert_eq!(
            String::from_utf8_lossy(&cpython.stdout).trim_end(),
            origin,
            "{python}: {}",
            String::from_utf8_lossy(&cpython.stderr)
        );
        // The error names the module's temporary path.
        let error = try_build(&dir, [("app.py", ORIGIN)], python, &[]).unwrap_err();
        assert!(
            error.contains("importing `mod`, which needs") && error.contains(reason),
            "{origin}: {error}"
        );
    }
}

// Bytecode and archives that the interpreter would find later, or not at all
// for a frozen module such as `stat` or a directory that a standard library
// package hides, leave the source that it runs. So do extension modules for
// other releases, which it passes over.
fn bundles_source_first_on_the_path(python: &str) {
    let dir = support::test_dir();
    let sites = layered_venv(&dir, python);
    let [early, late] = &sites;
    let lib = dir.join("lib");
    fs::create_dir(&lib).unwrap();
    fs::write(dir.join("own.py"), "ORIGIN = 'program'\n").unwrap();
    bytecode(python, &dir.join("own.pyc"), "program bytecode");
    fs::write(early.join("installed.py"), "ORIGIN = 'early'\n").unwrap();
    bytecode(python, &late.join("installed.pyc"), "late bytecode");
    fs::write(lib.join("editable.py"), "ORIGIN = 'lib'\n").unwrap();
    fs::write(early.join(format!("passed{}", suffix("3.10"))), "").unwrap();
    fs::write(late.join("passed.py"), "ORIGIN = 'late'\n").unwrap();
    bytecode(python, &dir.join("stat.pyc"), "program bytecode");
    fs::create_dir(dir.join("json")).unwrap();
    bytecode(python, &dir.join("json/decoder.pyc"), "program bytecode");
    // The archives come after `lib`, though `late` comes before it.
    for (site, paths) in [
        (early, format!("{}\n{}\n", late.display(), lib.display())),
        (late, String::new()),
    ] {
        archive(
            &site.join("last.zip"),
            &["installed.py", "editable.py"].map(|name| (name, "ORIGIN = 'archive'\n")),
        );
        fs::write(site.join("paths.pth"), format!("{paths}last.zip\n")).unwrap();
    }
    // The package's own directory is on the path, too.
    fs::create_dir(early.join("package")).unwrap();
    fs::write(early.join("package/__init__.py"), "").unwrap();
    fs::write(early.join("package/inner.py"), "ORIGIN = 'package'\n").unwrap();
    fs::write(early.join("package.pth"), "package\n").unwrap();
    let program = indoc! {"
        import editable, installed, json.decoder, own, package.inner, passed, stat

        def untyped(x):
            return x

        for module in (own, installed, editable, passed, package.inner):
            print(untyped(module.ORIGIN))
        print(hasattr(stat, 'ORIGIN'), hasattr(json.decoder, 'ORIGIN'))
    "};
    let binary = build(&dir, [("app.py", program)], python);
    let actual = run(&mut native(&binary));
    assert_same(python, &actual, &with_sites(python, &dir, &sites));
}

fn preserves_site_packages_order(python: &str) {
    let dir = support::test_dir();
    let [early, late] = layered_venv(&dir, python);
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

// Packages span the entries of `sys.path` that they span in CPython, unless
// a regular package comes first.
fn spans_site_packages(python: &str) {
    let dir = support::test_dir();
    let sites = layered_venv(&dir, python);
    let (own, [early, late]) = (dir.to_path_buf(), &sites);
    let extend = "__path__ = __import__('pkgutil').extend_path(__path__, __name__)\n";
    for (root, name, source) in [
        (&own, "spread/own.py", "VALUE = 1\n"),
        (early, "spread/first.py", "VALUE = 2\n"),
        (late, "spread/second.py", "VALUE = 3\n"),
        (early, "shared/left.py", "VALUE = 20\n"),
        (late, "shared/right.py", "VALUE = 22\n"),
        (early, "regular/__init__.py", ""),
        (late, "regular/extra.py", ""),
        (early, "extended/__init__.py", extend),
        (early, "extended/left.py", "VALUE = 'left'\n"),
        (late, "extended/__init__.py", extend),
        (late, "extended/right.py", "VALUE = 'right'\n"),
        (&own, "mine/__init__.py", extend),
        (late, "mine/theirs.py", "VALUE = 'theirs'\n"),
        (
            late,
            "email.late-1.0.dist-info/METADATA",
            "Metadata-Version: 2.1\nName: email.late\nVersion: 1.0\n",
        ),
        (
            late,
            "email.late-1.0.dist-info/RECORD",
            "shared/right.py,,\nshared/data.txt,,\nregular/extra.py,,\n\
             extended/__init__.py,,\nextended/right.py,,\n\
             email.late-1.0.dist-info/METADATA,,\nemail.late-1.0.dist-info/RECORD,,\n",
        ),
        (late, "shared/data.txt", "data\n"),
    ] {
        let path = root.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let program = indoc! {"
        import importlib.metadata
        import multiprocessing
        import sys
        from importlib.resources import files
        from importlib.util import find_spec

        import extended.left
        import extended.right
        import mine.theirs
        import regular
        import shared.left
        import shared.right
        import spread.first
        import spread.own
        import spread.second

        def untyped(x):
            return x

        def total(queue):
            import shared.left
            import shared.right
            queue.put((shared.left.VALUE + shared.right.VALUE, len(shared.__path__)))

        if __name__ == '__main__':
            for package in (spread, shared, regular, extended, mine):
                print(package.__name__, untyped(len(package.__path__)))
            print(spread.own.VALUE, spread.first.VALUE, spread.second.VALUE)
            print(extended.left.VALUE, extended.right.VALUE, mine.theirs.VALUE)
            print(find_spec('regular.extra'))
            print(files('shared').joinpath('data.txt').read_text().strip())
            listed = importlib.metadata.files('email.late')
            print([str(file) for file in listed if file.name == 'right.py' and file.locate().exists()])
            for method in sys.argv[1:]:
                context = multiprocessing.get_context(method)
                queue = context.Queue()
                worker = context.Process(target=total, args=(queue,))
                worker.start()
                print(method, *queue.get())
                worker.join()
    "};
    let binary = build(&dir, [("app.py", program)], python);
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", env::join_paths(&sites).unwrap())
        .arg("app.py")
        .args(START_METHODS));
    assert!(expected.status.success(), "{python}: {expected:?}");
    for safe in [false, true] {
        let mut command = native(&binary);
        if safe {
            command.env("PYTHONSAFEPATH", "1");
        }
        assert_same(python, &run(command.args(START_METHODS)), &expected);
    }
}
