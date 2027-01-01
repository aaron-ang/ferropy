use super::common::START_METHODS;
use std::{fs, path::Path};

use indoc::{formatdoc, indoc};

use crate::support::{self, Program, per_release};

use super::common::{
    assert_same, build, build_natively, cpython, native, other_release, run, try_build,
    try_build_with, venv,
};

per_release!(free_threaded:
    imports_like_cpython,
    keeps_the_working_directory_off_a_safe_path,
    imports_an_entry_by_any_name,
    includes_named_modules,
    bundles_modules_that_calls_load,
    warns_of_modules_that_computed_names_load,
    bundles_doctest_imports,
    ignores_doctests_the_program_never_runs,
    skips_doctest_imports_of_absent_modules,
    checks_standard_library_includes,
    bundles_local_typing_extensions,
    bundles_modules_beside_stubs,
    bundles_what_type_checking_hides,
    follows_a_local_type_checking_constant,
    bundles_the_native_marker,
    preserves_a_local_native_marker,
);

per_release!(default:
    rejects_unknown_includes,
);

per_release!(["3.15" python_3_15]: lazy_imports_like_cpython);

fn imports_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("fallback/layout", "layout.py");
    let binary = build(&dir, &program, python);
    let expected = cpython(python, &dir, program.entry(), &[]);
    assert_same(python, &run(&mut native(&binary)), &expected);
    // Under `PYTHONSAFEPATH`, `python layout.py` leaves the script's
    // directory off `sys.path` and fails to import `utils`. The binary
    // diverges on purpose: its bundled modules belong to the application, so
    // they stay importable and it matches CPython run without the variable.
    let safe = run(native(&binary).env("PYTHONSAFEPATH", "1"));
    assert_same(python, &safe, &expected);
}

// Under `PYTHONSAFEPATH`, the binary puts only its bundled `program/`
// directory first on `sys.path`, never the working directory, so a module
// planted there stays hidden, and a worker under each start method still
// imports a bundled module. `python probe.py` cannot import `helper` under the variable, so
// there is no CPython run to compare with.
fn keeps_the_working_directory_off_a_safe_path(python: &str) {
    let dir = support::test_dir();
    let probe: &[(&str, &str)] = &[
        (
            "probe.py",
            indoc! {"
                import importlib.util, multiprocessing, os, sys
                from concurrent.futures import ProcessPoolExecutor

                def bundled():
                    import helper
                    return helper.NAME, importlib.util.find_spec('planted') is None

                if __name__ == '__main__':
                    print(
                        sys.path[0] == os.path.dirname(__file__),
                        os.path.basename(os.path.dirname(sys.prefix)) == 'stdlib',
                        importlib.util.find_spec('planted') is None,
                    )
                    context = multiprocessing.get_context(sys.argv[1])
                    with ProcessPoolExecutor(1, mp_context=context) as pool:
                        print(*pool.submit(bundled).result())
            "},
        ),
        ("helper.py", "NAME = 'helper'\n"),
    ];
    let binary = build(&dir, probe, python);
    fs::write(dir.join("planted.py"), "").unwrap();
    for method in START_METHODS {
        let output = run(native(&binary)
            .arg(method)
            .current_dir(&dir)
            .env("PYTHONSAFEPATH", "1"));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            "True True True\nhelper True\n",
            "{python} {method}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

// No import statement can name `my-app`, but `importlib` still finds it.
fn imports_an_entry_by_any_name(python: &str) {
    let dir = support::test_dir();
    let entry: &[(&str, &str)] = &[(
        "my-app.py",
        indoc! {"
            import importlib
            if __name__ == '__main__':
                print(importlib.import_module('my-app').__name__)
        "},
    )];
    let native = run(&mut native(&build(&dir, entry, python)));
    assert_same(python, &native, &cpython(python, &dir, entry[0].0, &[]));
}

// Modules the program imports by computed names run only when `--include`
// names them: an installed module and a module of the program's own, with
// its package, which it never imports, and the module it imports.
fn includes_named_modules(python: &str) {
    let dir = support::test_dir();
    venv(&dir, python);
    let program: &[(&str, &str)] = &[
        (
            "dynamic.py",
            indoc! {r#"
                import importlib

                def untyped(x):
                    return x

                for name in ["unused", "plugins." + "first"]:
                    print(untyped(importlib.import_module(name).__name__))
            "#},
        ),
        ("plugins/__init__.py", "print('plugins')\n"),
        ("plugins/first.py", "import helper\n"),
        ("helper.py", "print('helper')\n"),
    ];
    // Windows can still hold the first executable open when the second
    // build starts. Give it its own name before running it.
    let without = dir.join(support::exe("without_includes"));
    fs::rename(build(&dir, program, python), &without).unwrap();
    let without = run(&mut native(&without));
    // The traceback holds paths in the cache, so check its last line.
    let error = String::from_utf8_lossy(&without.stderr);
    assert!(
        error.contains("ModuleNotFoundError: No module named 'unused'"),
        "{error}"
    );
    let args = ["--include", "unused", "--include", "plugins.first"];
    let binary = try_build(&dir, program, python, &args).unwrap_or_else(|error| panic!("{error}"));
    let native = run(&mut native(&binary));
    // The fixture stays free of bytecode.
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", support::fixture("packages/site"))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(program[0].0));
    assert_same(python, &native, &expected);
}

// `pkgutil` lists the submodules of the program's own package and of an
// installed one, which import what nothing else does, and `__import__` loads
// what a literal names. A submodule with invalid syntax fails as it loads.
fn bundles_modules_that_calls_load(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    fs::create_dir_all(site.join("hub")).unwrap();
    fs::create_dir_all(site.join("ns/inner")).unwrap();
    for (name, source) in [
        (
            "hub/__init__.py",
            indoc! {"
                import importlib, pkgutil

                def load():
                    for module in pkgutil.iter_modules(__path__):
                        importlib.import_module(f'{__name__}.{module.name}')
                    __import__('supplied')
                    try:
                        __import__('invalid')
                    except SyntaxError as error:
                        print(type(error).__name__)
            "},
        ),
        ("ns/inner/__init__.py", ""),
        ("ns/inner/two.py", "from tinyns.b import VALUE as NAME\n"),
        ("hub/one.py", "import tinydep\nprint(tinydep.double(4))\n"),
    ] {
        fs::write(site.join(name), source).unwrap();
    }
    let program: &[(&str, &str)] = &[
        (
            "loader.py",
            indoc! {"
                import pkgutil

                import hub
                import ns.inner
                import plugins


                def untyped(x):
                    return x


                def load() -> None:
                    path = plugins.__path__
                    for _, name, _ in pkgutil.walk_packages(path, f'{plugins.__name__}.'):
                        try:
                            print(name, __import__(name, fromlist=['_']).NAME)
                        except SyntaxError as error:
                            print(name, type(error).__name__)


                load()
                hub.load()
                print([module.name for module in pkgutil.iter_modules(ns.inner.__path__)])
                print(pkgutil.resolve_name('ns.inner.two').NAME)
                print(untyped(__import__('named').NAME))
                __import__('unused', level=0)
                print(__import__('plain', fromlist=['part', '']).part.NAME)
                print(__import__('starred', fromlist=['*']).part.NAME)
                part = untyped('part')
                print(__import__('asked', fromlist=[part]).part.NAME)
                print(__import__(f'started.{part}').part.NAME)
                import siblings.loader
                print(__import__('formatted.%s' % part).part.NAME)
            "},
        ),
        ("starred/__init__.py", "__all__ = ['part']\n"),
        ("starred/part.py", "NAME = 'starred'\n"),
        ("asked/__init__.py", ""),
        ("asked/part.py", "NAME = 'asked'\n"),
        ("siblings/__init__.py", ""),
        (
            "siblings/loader.py",
            "for name in ['part']:\n    print(__import__(f'{__package__}.{name}').part.NAME)\n",
        ),
        ("siblings/part.py", "NAME = 'sibling'\n"),
        ("started/__init__.py", ""),
        ("started/part.py", "NAME = 'started'\n"),
        ("formatted/__init__.py", ""),
        ("formatted/part.py", "NAME = 'formatted'\n"),
        ("plain/__init__.py", ""),
        ("plain/part.py", "NAME = 'part'\n"),
        ("invalid.py", "print 'python 2'\n"),
        ("supplied.py", "print('supplied')\n"),
        ("plugins/__init__.py", ""),
        ("plugins/broken.py", "print 'python 2'\n"),
        ("plugins/first.py", "from helper import NAME\n"),
        ("plugins/deep/__init__.py", "NAME = 'deep'\n"),
        ("plugins/deep/second.py", "NAME = 'second'\n"),
        ("helper.py", "NAME = 'helper'\n"),
        ("named.py", "NAME = 'named'\n"),
    ];
    let expected = run(support::cpython(python)
        .current_dir({
            Program::from(program).write(&dir);
            &dir
        })
        .env("PYTHONPATH", &site)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(program[0].0));
    for backend in ["source", "auto"] {
        // Windows may still hold the binary that just ran.
        let binary = support::exe(backend);
        let args = ["--backend", backend, "-o", &binary];
        let (_, warning) = try_build_with(&dir, program, python, &args, &[])
            .unwrap_or_else(|error| panic!("{error}"));
        assert!(!warning.contains("cannot tell"), "{warning}");
        assert_same(python, &run(&mut native(&dir.join(binary))), &expected);
    }
}

fn warns_of_modules_that_computed_names_load(python: &str) {
    let dir = support::test_dir();
    let program: &[(&str, &str)] = &[
        (
            "computed.py",
            indoc! {"
                import pkgutil
                import plugins
                import searches

                prefix = 'other.'

                def load(name):
                    return __import__(name)

                for module in pkgutil.iter_modules(plugins.__path__):
                    __import__(f'plugins.{module.name}')
                    __import__(f'other.{module.name}')
                    __import__(prefix + module.name)
                    __import__(plugins.__name__ + '.' + module.name)
                for module in pkgutil.iter_modules(plugins.__path__, prefix):
                    __import__(module.name)
                for module in pkgutil.iter_modules(plugins.__path__):
                    __import__(module.name)
            "},
        ),
        ("plugins/__init__.py", ""),
        ("plugins/first.py", ""),
        (
            "searches.py",
            indoc! {"
                from pkgutil import iter_modules as modules

                def search(package):
                    return modules(package.__path__)
            "},
        ),
    ];
    let (_, warning) = try_build_with(&dir, program, python, &["--backend", "source"], &[])
        .unwrap_or_else(|error| panic!("{error}"));
    for expected in [
        "warning: computed.py:8:12: cannot tell which module `__import__` loads, so the binary \
         may lack modules; name them with `--include`\n",
        "warning: computed.py:12:5: cannot tell which module `__import__` loads, so the binary \
         may lack modules; name them with `--include`\n",
        "warning: computed.py:13:5: cannot tell which module `__import__` loads, so the binary \
         may lack modules; name them with `--include`\n",
        "warning: computed.py:16:5: cannot tell which module `__import__` loads, so the binary \
         may lack modules; name them with `--include`\n",
        "warning: computed.py:18:5: cannot tell which module `__import__` loads, so the binary \
         may lack modules; name them with `--include`\n",
        "warning: searches.py:4:12: cannot tell which package `pkgutil.iter_modules` searches, \
         so the binary may lack modules; name them with `--include`\n",
    ] {
        assert!(
            warning.replace("\r\n", "\n").contains(expected),
            "{warning}"
        );
    }
    assert_eq!(warning.matches("cannot tell").count(), 6, "{warning}");
}

// The examples in docstrings import modules when `doctest` runs them: an
// installed module and a module of the program's own, with its package and
// the module it imports, and a package's module that an example of the
// package imports relatively, none of which anything else imports.
fn bundles_doctest_imports(python: &str) {
    let dir = support::test_dir();
    venv(&dir, python);
    let program: &[(&str, &str)] = &[
        (
            "examples.py",
            indoc! {r#"
                doctest = __import__('runner').doctest


                def untyped(x):
                    """
                    >>> import unused
                    never imported
                    >>> if True:
                    ...     from plugins import first
                    plugins
                    helper
                    """
                    return x


                print(untyped(doctest.testmod()))
                import plugins
                print(doctest.testmod(plugins))
            "#},
        ),
        (
            "plugins/__init__.py",
            indoc! {r#"
                """
                >>> from .second import NAME
                second
                """
                print('plugins')
            "#},
        ),
        ("runner.py", "import doctest\n"),
        ("plugins/first.py", "import helper\n"),
        ("plugins/second.py", "print('second')\nNAME = 1\n"),
        ("helper.py", "print('helper')\n"),
    ];
    let native = run(&mut native(&build(&dir, program, python)));
    // The fixture stays free of bytecode.
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", support::fixture("packages/site"))
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(program[0].0));
    assert_same(python, &native, &expected);
}

// A program that never imports `doctest` never runs its examples, so their
// imports neither join the build nor fail it.
fn ignores_doctests_the_program_never_runs(python: &str) {
    let dir = support::test_dir();
    let program = indoc! {r#"
        def untyped(x):
            """
            >>> import test
            """
            return x


        print(untyped(1))
    "#};
    let binary = build(&dir, [("app.py", program)], python);
    let expected = cpython(python, &dir, "app.py", &[]);
    assert_same(python, &run(&mut native(&binary)), &expected);
}

// A doctest example that imports a module nowhere to be found builds, and
// fails as the example does in CPython. The report names the file, so only
// its exception line is compared.
fn skips_doctest_imports_of_absent_modules(python: &str) {
    let dir = support::test_dir();
    let program = indoc! {r#"
        import contextlib
        import doctest
        import io


        def untyped(x):
            """
            >>> import absent_module
            """
            return x


        with contextlib.redirect_stdout(io.StringIO()) as report:
            results = doctest.testmod()
        print(untyped(results))
        print([line for line in report.getvalue().splitlines() if "Error:" in line])
    "#};
    let binary = build(&dir, [("app.py", program)], python);
    let expected = cpython(python, &dir, "app.py", &[]);
    assert_same(python, &run(&mut native(&binary)), &expected);
}

// Check the actual interpreter's standard library, including a source
// module without a typeshed stub, an extension, a builtin, a submodule,
// the alias for the platform's path module and the module only this
// platform has. Imports that the program or an included installed module
// guards may name modules of other platforms, as `subprocess` imports
// `_winapi` only on Windows, while an include names a module the binary
// must import, so one of another platform fails the build as its import
// fails in CPython.
fn checks_standard_library_includes(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    let guarded = indoc! {"
        try:
            import msvcrt
        except ImportError:
            msvcrt = None
        try:
            import _overlapped
        except ImportError:
            _overlapped = None

        VALUE = (msvcrt is None, _overlapped is None)
    "};
    fs::write(site.join("guarded.py"), guarded).unwrap();
    let (platform, other) = if cfg!(windows) {
        ("nt", "posix")
    } else {
        ("posix", "nt")
    };
    let program = formatdoc! {"
        import importlib

        try:
            import winreg
        except ImportError:
            winreg = None
        try:
            import _winapi
        except ImportError:
            _winapi = None
        try:
            import {other}
        except ImportError:
            {other} = None

        print(importlib.import_module('guarded').VALUE)
        print(winreg is None, _winapi is None, {other} is None)
        for name in ['_strptime', '_elementtree', 'sys', 'json.decoder', 'os.path', '{platform}']:
            print(importlib.import_module(name).__name__)
    "};
    let args = [
        "--include",
        "_strptime",
        "--include",
        "_elementtree",
        "--include",
        "sys",
        "--include",
        "json.decoder",
        "--include",
        "os.path",
        "--include",
        platform,
        "--include",
        "guarded",
    ];
    let app = [("app.py", program.as_str())];
    let binary = try_build(&dir, app, python, &args).unwrap_or_else(|error| panic!("{error}"));
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", &site)
        .arg("app.py"));
    assert_same(python, &run(&mut native(&binary)), &expected);

    let rejection = |name| try_build(&dir, app, python, &["--include", name]).unwrap_err();
    insta::assert_snapshot!(rejection("json.nosuch"), @"error[unresolved-import]: `--include json.nosuch` without such a module in the program, its Python environment or the standard library is not supported");
    #[cfg(not(windows))]
    {
        insta::assert_snapshot!(rejection("winreg"), @"error[unresolved-import]: `--include winreg` without such a module in the program, its Python environment or the standard library is not supported");
        insta::assert_snapshot!(rejection("_winapi"), @"error[unresolved-import]: `--include _winapi` without such a module in the program, its Python environment or the standard library is not supported");
    }
    #[cfg(windows)]
    insta::assert_snapshot!(rejection("posix"), @"error[unresolved-import]: `--include posix` without such a module in the program, its Python environment or the standard library is not supported");
}

fn bundles_local_typing_extensions(python: &str) {
    let dir = support::test_dir();
    for (entry, args) in [
        ("app.py", &[][..]),
        ("dynamic.py", &["--include", "typing_extensions"][..]),
    ] {
        let program = Program::fixture("local_typing_extensions", entry);
        let binary =
            try_build(&dir, program, python, args).unwrap_or_else(|error| panic!("{error}"));
        let expected = cpython(python, &dir, entry, &[]);
        assert_same(python, &run(&mut native(&binary)), &expected);
    }
}

// ty reads the stub beside a module, while the program runs the module. A
// stub alone gives the program nothing to import.
fn bundles_modules_beside_stubs(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("fallback/stubs", "app.py");
    for backend in ["source", "auto"] {
        let (binary, _) = try_build_with(&dir, &program, python, &["--backend", backend], &[])
            .unwrap_or_else(|error| panic!("{error}"));
        let expected = cpython(python, &dir, program.entry(), &[]);
        assert_same(python, &run(&mut native(&binary)), &expected);
    }
}

// An `--include` that names no module, even one the program imports where
// it handles the failure, or a standard library package the archive leaves
// out, fails the build, and `check` with the same error. The report is checked for a fragment because its
// fallback warning names the release.
fn rejects_unknown_includes(python: &str) {
    let dir = support::test_dir();
    let program = indoc! {"
        try:
            import nosuch
        except ImportError:
            nosuch = None

        def f(x):
            return x
    "};
    let rejection = |name| {
        let args = ["--include", name];
        let error = try_build(&dir, [("app.py", program)], python, &args).unwrap_err();
        let check = support::ferropy(&dir)
            .env_remove("VIRTUAL_ENV")
            .env_remove("CONDA_PREFIX")
            .args(["check", "--python-version", python])
            .args(args)
            .arg("app.py")
            .output()
            .unwrap();
        assert_eq!(check.status.code(), Some(1));
        assert_eq!(String::from_utf8_lossy(&check.stderr), error);
        error
    };
    insta::assert_snapshot!(rejection("nosuch"), @"error[unresolved-import]: `--include nosuch` without such a module in the program, its Python environment or the standard library is not supported");
    insta::assert_snapshot!(rejection("nosuch.module"), @"error[unresolved-import]: `--include nosuch.module` without such a module in the program, its Python environment or the standard library is not supported");
    insta::assert_snapshot!(rejection("test"), @"error[unsupported-syntax]: `--include test` in a program that runs in the embedded interpreter is not supported");
}

fn bundles_the_native_marker(python: &str) {
    let dir = support::test_dir();
    // The marker comes with the binary, not from the environment, which may
    // be another release's.
    venv(&dir, other_release(python));
    let source = indoc! {"
        from ferropy import native as mark

        @mark
        def greet(name):
            return 'Hello, ' + name

        print(greet('Ada'))
    "};
    let program: &[(&str, &str)] = &[("main.py", source)];
    let binary = build(&dir, program, python);
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env(
            "PYTHONPATH",
            Path::new(env!("CARGO_MANIFEST_DIR")).join("python"),
        )
        .arg("main.py"));
    assert_same(python, &run(&mut native(&binary)), &expected);
}

fn preserves_a_local_native_marker(python: &str) {
    let dir = support::test_dir();
    let program: &[(&str, &str)] = &[
        (
            "main.py",
            indoc! {"
                import ferropy

                @ferropy.native
                def greet(name):
                    return 'Hello, ' + name

                print(greet('Ada'))
            "},
        ),
        (
            "ferropy.py",
            indoc! {"
                def native(function):
                    print('local decorator')
                    return function
            "},
        ),
    ];
    let binary = build(&dir, program, python);
    let expected = cpython(python, &dir, "main.py", &[]);
    assert_same(python, &run(&mut native(&binary)), &expected);
}

// The program's `guards` package prints the name of each module it imports
// around tests of `TYPE_CHECKING`, and an installed copy does the same.
fn bundles_what_type_checking_hides(python: &str) {
    let dir = support::test_dir();
    let site = venv(&dir, python);
    let program = Program::fixture("fallback/type_checking", "app.py");
    for (path, source) in program.modules() {
        if let Some(path) = path.strip_prefix("guards/") {
            let path = site.join("installed_guards").join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, source).unwrap();
        }
    }
    let binary = build(&dir, &program, python);
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .env("PYTHONPATH", &site)
        .arg(program.entry()));
    assert_same(python, &run(&mut native(&binary)), &expected);
}

fn follows_a_local_type_checking_constant(python: &str) {
    let dir = support::test_dir();
    let program = [
        (
            "app.py",
            indoc! {"
                from typing_extensions import TYPE_CHECKING

                if TYPE_CHECKING:
                    import loaded
            "},
        ),
        ("typing_extensions.py", "TYPE_CHECKING = True\n"),
        ("loaded.py", "print(__name__)\n"),
    ];
    let binary = build(&dir, program, python);
    let expected = cpython(python, &dir, "app.py", &[]);
    assert_same(python, &run(&mut native(&binary)), &expected);
}

// A lazy import in a module that native functions read resolves on first
// use, as `LOAD_GLOBAL` resolves it, and an unused one never loads.
fn lazy_imports_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = [
        (
            "app.py",
            indoc! {"
                __lazy_modules__ = ['listed']
                import listed
                import lib
                lazy import m
                lazy from m2 import g
                lazy import unused


                def use() -> int:
                    return m.f() + g() + lib.use()


                def listed_value() -> int:
                    return listed.value()


                exec(\"print('dynamic')\")
                print('start')
                print(use(), listed_value())
            "},
        ),
        (
            "m.py",
            "print('loading m')\n\n\ndef f() -> int:\n    return 7\n",
        ),
        (
            "m2.py",
            "print('loading m2')\n\n\ndef g() -> int:\n    return 5\n",
        ),
        ("unused.py", "print('loading unused')\n"),
        (
            "listed.py",
            "print('loading listed')\n\n\ndef value() -> int:\n    return 3\n",
        ),
        (
            "lib.py",
            indoc! {"
                lazy import m
                lazy from m2 import g as h
                print('lib loaded')


                def use() -> int:
                    return m.f() + h()
            "},
        ),
    ];
    let binary = build_natively(&dir, program, python, "6 of its 12");
    let expected = cpython(python, &dir, "app.py", &[]);
    assert_same(python, &run(&mut native(&binary)), &expected);
}
