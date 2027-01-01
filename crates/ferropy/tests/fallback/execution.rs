#[cfg(any(target_os = "linux", windows))]
use std::ffi::OsStr;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStrExt as _;
#[cfg(windows)]
use std::{ffi::OsString, os::windows::ffi::OsStringExt as _};
use std::{fs, process::Output};

#[cfg(unix)]
use indoc::formatdoc;
use indoc::indoc;

use crate::support::{self, Invocation, Program, per_release};

use super::common::{assert_same, build, cpython, last_line, native, run};
#[cfg(unix)]
use super::common::{other_release, venv};

per_release!(free_threaded:
    runs_like_cpython,
    follows_interpreter_settings,
    exports_the_c_api,
    exits_like_cpython,
    passes_arguments_and_standard_input,
    raises_like_cpython,
    runs_from_another_directory,
    reads_standard_library_resources,
);

per_release!([
    "3.11" python_3_11,
    "3.12" python_3_12,
]:
    loads_standard_library_grammars,
);

#[cfg(target_os = "linux")]
per_release!(free_threaded:
    runs_with_non_utf8_paths,
);

// CPython 3.12 and 3.13 key their cache of extension modules on each
// file's path as strict UTF-8, so they cannot import one from a path that
// holds an unpaired surrogate, such as the `_socket` that `multiprocessing`
// needs on Windows. Linux builds compile `_socket` in.
#[cfg(windows)]
per_release!([
    "3.11" python_3_11,
    "3.14" python_3_14,
    "3.15" python_3_15,
    "3.14t" python_3_14t,
    "3.15t" python_3_15t,
]:
    runs_with_unpaired_surrogate_paths,
);

#[cfg(unix)]
per_release!(free_threaded_only:
    follows_a_free_threaded_environment,
);

// Untyped code, the standard library, C extension modules and a module of
// the program's own. JSON keeps the arguments ASCII on every console.
fn runs_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("fallback/program", "program.py");
    let binary = build(&dir, &program, python);
    let args = ["one", "two words", "é", "😀"];
    let mut native = run(native(&binary).args(args));
    let mut expected = cpython(python, &dir, program.entry(), &args);
    let decode =
        |output: &mut Output| -> Vec<String> { serde_json::from_str(&last_line(output)).unwrap() };
    // `sys.argv[0]` is the binary as invoked.
    let mut invoked = decode(&mut expected);
    binary.to_str().unwrap().clone_into(&mut invoked[0]);
    assert_eq!(decode(&mut native), invoked, "{python}");
    assert_same(python, &native, &expected);
}

fn reads_standard_library_resources(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(indoc! {"
        import hashlib
        import importlib.resources

        for package, name in [
            ('pydoc_data', '_pydoc.css'),
            ('venv', 'scripts/common/activate'),
        ]:
            resource = importlib.resources.files(package).joinpath(name)
            print(package, hashlib.sha256(resource.read_bytes()).hexdigest())
    "});
    let binary = build(&dir, &program, python);
    let actual = run(&mut native(&binary));
    assert!(actual.status.success(), "{python}: {actual:?}");
    assert_same(
        python,
        &actual,
        &cpython(python, &dir, program.entry(), &[]),
    );
}

fn loads_standard_library_grammars(python: &str) {
    let dir = support::test_dir();
    let program = Program::from(indoc! {"
        import warnings

        with warnings.catch_warnings():
            warnings.simplefilter('ignore', DeprecationWarning)
            from lib2to3.refactor import RefactoringTool

        tool = RefactoringTool(['lib2to3.fixes.fix_print'])
        print(str(tool.refactor_string('print 42\\n', 'example.py')), end='')
    "});
    let binary = build(&dir, &program, python);
    let actual = run(&mut native(&binary));
    assert!(actual.status.success(), "{python}: {actual:?}");
    assert_same(
        python,
        &actual,
        &cpython(python, &dir, program.entry(), &[]),
    );
}

// Settings the interpreter reads from the environment. With `PYTHONINSPECT`
// it enters its prompt after the script, and the closed stdin ends it,
// except on Windows under 3.13, as the loop below explains.
fn follows_interpreter_settings(python: &str) {
    let dir = support::test_dir();
    let probe: &[(&str, &str)] = &[(
        "settings.py",
        indoc! {"
            import sys
            print(sys.flags.dont_write_bytecode, sys.dont_write_bytecode)
            print(sys.flags.utf8_mode, sys.getfilesystemencoding(), sys.stdout.encoding)
            print(sys.flags.inspect)
        "},
    )];
    let binary = build(&dir, probe, python);
    for env in [
        None,
        Some(("PYTHONDONTWRITEBYTECODE", "1")),
        Some(("PYTHONUTF8", "1")),
        Some(("PYTHONINSPECT", "1")),
    ] {
        let mut native = native(&binary);
        let mut expected = support::cpython(python);
        expected.current_dir(&dir).arg("settings.py");
        for command in [&mut native, &mut expected] {
            command.envs(env);
            // Windows reports the null device that stands in for stdin as a
            // console, so CPython 3.13 starts its new prompt, fails to read
            // the console's size and retries forever. Neither side can match
            // a hang, so both run the basic prompt there, and the new prompt
            // goes untested on Windows 3.13. 3.11 and 3.12 have no new
            // prompt, and later releases end at the closed stdin.
            let inspect = matches!(env, Some(("PYTHONINSPECT", _)));
            if cfg!(windows) && inspect && python.trim_end_matches('t') == "3.13" {
                command.env("PYTHON_BASIC_REPL", "1");
            }
        }
        assert_same(
            &format!("{python} {env:?}"),
            &run(&mut native),
            &run(&mut expected),
        );
    }
}

// A call into the C API through `ctypes.pythonapi`, which looks the function
// up among the symbols that the executable exports, as extension modules do.
fn exports_the_c_api(python: &str) {
    let dir = support::test_dir();
    let c_api: &[(&str, &str)] = &[(
        "c_api.py",
        indoc! {"
            import ctypes

            def untyped(x):
                return x

            new = ctypes.pythonapi.PyLong_FromLong
            new.argtypes = [ctypes.c_long]
            new.restype = ctypes.py_object
            print(untyped(new(41)) + 1)
        "},
    )];
    let native = run(&mut native(&build(&dir, c_api, python)));
    assert_same(python, &native, &cpython(python, &dir, c_api[0].0, &[]));
}

fn exits_like_cpython(python: &str) {
    let dir = support::test_dir();
    let exits: &[(&str, &str)] = &[(
        "exits.py",
        indoc! {"
            import sys

            def leave(status):
                sys.exit(status)

            print('bye')
            leave(3)
        "},
    )];
    let native = run(&mut native(&build(&dir, exits, python)));
    assert_same(python, &native, &cpython(python, &dir, exits[0].0, &[]));
}

fn passes_arguments_and_standard_input(python: &str) {
    let dir = support::test_dir();
    let program: &[(&str, &str)] = &[(
        "program.py",
        indoc! {"
            import sys

            print(sys.argv[1:], input())
            for line in sys.stdin:
                print(repr(line))
        "},
    )];
    let invocation = Invocation {
        args: &["one", "two words"],
        stdin: b"first\nsecond\nlast",
    };
    let native = support::run_with(&mut native(&build(&dir, program, python)), invocation);
    let expected = support::run_with(
        support::cpython(python).current_dir(&dir).arg(program[0].0),
        invocation,
    );
    assert_same(python, &native, &expected);
}

fn raises_like_cpython(python: &str) {
    let dir = support::test_dir();
    let raises: &[(&str, &str)] = &[(
        "raises.py",
        indoc! {"
            def f(x):
                return {}[x]

            print('start')
            f('key')
        "},
    )];
    let native = run(&mut native(&build(&dir, raises, python)));
    let traceback = String::from_utf8_lossy(&native.stderr);
    assert!(traceback.contains("    return {}[x]"), "{traceback}");
    assert_same(python, &native, &cpython(python, &dir, raises[0].0, &[]));
}

// Linux permits non-UTF-8 filenames. APFS requires valid UTF-8.
#[cfg(target_os = "linux")]
fn runs_with_non_utf8_paths(python: &str) {
    runs_from_paths(
        python,
        OsStr::from_bytes(b"cache-\xff"),
        OsStr::from_bytes(b"app-\xfe"),
    );
}

// NTFS names are UTF-16 code units, so they can hold an unpaired surrogate,
// which no UTF-8 string can.
#[cfg(windows)]
fn runs_with_unpaired_surrogate_paths(python: &str) {
    let name = |prefix: &str, suffix: &str| {
        let units: Vec<u16> = prefix
            .encode_utf16()
            .chain([0xD800])
            .chain(suffix.encode_utf16())
            .collect();
        OsString::from_wide(&units)
    };
    runs_from_paths(python, &name("cache-", ""), &name("app-", ".exe"));
}

// Run a program with the cache in `cache` and then as a copy of the binary
// named `binary`, both in the test directory, as CPython runs it. A spawn
// worker starts from the binary and, with `FERROPY_CACHE_DIR` gone, shares
// the parent's `sys.prefix` only if it inherits the cache path. It uses an
// executor rather than a pool, as `processes.py` explains.
#[cfg(any(target_os = "linux", windows))]
fn runs_from_paths(python: &str, cache: &OsStr, binary: &OsStr) {
    let dir = support::test_dir();
    let source = indoc! {"
        import multiprocessing, os, sys
        from concurrent.futures import ProcessPoolExecutor
        import helper

        def probe(prefix):
            paths = (sys.executable, sys._base_executable, __file__)
            return [os.path.isfile(path) for path in paths], sys.prefix == prefix

        if __name__ == '__main__':
            for path in (sys.argv[0], sys.executable, sys._base_executable, __file__):
                print(os.path.isfile(path))
            os.environ.pop('FERROPY_CACHE_DIR', None)
            context = multiprocessing.get_context('spawn')
            with ProcessPoolExecutor(1, mp_context=context) as executor:
                print(executor.submit(probe, sys.prefix).result())
            if sys.flags.safe_path:
                print(sys.path[0] == os.path.dirname(__file__), helper.NAME)
    "};
    let program = [("paths.py", source), ("helper.py", "NAME = 'helper'\n")];
    let built = build(&dir, program, python);
    let cache = dir.join(cache);
    let expected = cpython(python, &dir, "paths.py", &[]);
    let output = run(native(&built).env("FERROPY_CACHE_DIR", &cache));
    assert_same(python, &output, &expected);
    assert!(cache.join("run").is_dir());

    // Windows can refuse to rename a binary that has just run.
    let copied = dir.join(binary);
    fs::copy(built, &copied).unwrap();
    let output = run(native(&copied).env("FERROPY_CACHE_DIR", &cache));
    assert_same(python, &output, &expected);

    // Under `PYTHONSAFEPATH`, the binary still puts its bundled `program/`
    // directory first on `sys.path`, which holds the cache path. `python
    // paths.py` cannot import `helper` under the variable, so there is no
    // CPython run to compare with.
    let output = run(native(&copied)
        .env("FERROPY_CACHE_DIR", &cache)
        .env("PYTHONSAFEPATH", "1"));
    let stdout = |output: &Output| String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n");
    assert_eq!(
        stdout(&output),
        format!("{}True helper\n", stdout(&expected)),
        "{python}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// Without --python-version, a program whose virtual environment is
// free-threaded runs without the GIL, as the environment's interpreter does.
// Only the layout of a Unix environment shows the build. A program that
// targets another release runs on that release's default build.
#[cfg(unix)]
fn follows_a_free_threaded_environment(python: &str) {
    let dir = support::test_dir();
    venv(&dir, python);
    let program = Program::from([(
        "gil.py",
        indoc! {r#"
            import sys, sysconfig

            def untyped(x):
                return x

            print(untyped(sys._is_gil_enabled()), sysconfig.get_config_var("Py_GIL_DISABLED"))
            print(sys.version_info[:2], sys.abiflags)
        "#},
    )]);
    program.write(&dir);
    let build = || {
        support::stdout(
            support::ferropy(&dir)
                .env_remove("VIRTUAL_ENV")
                .env_remove("CONDA_PREFIX")
                .args(["build", program.entry()]),
        );
        run(&mut native(&dir.join("gil")))
    };
    assert_same(
        python,
        &build(),
        &cpython(python, &dir, program.entry(), &[]),
    );

    let other = other_release(python);
    fs::write(
        dir.join("ty.toml"),
        formatdoc! {r#"
            [environment]
            python-version = "{other}"
        "#},
    )
    .unwrap();
    let native = build();
    let stdout = String::from_utf8_lossy(&native.stdout);
    assert_eq!(stdout.lines().next(), Some("True 0"), "{python}");
}

// A binary written to another directory, twice, runs from there, with the
// libraries it loads from its directory on Windows.
fn runs_from_another_directory(python: &str) {
    let dir = support::test_dir();
    let out = dir.join("out");
    fs::create_dir_all(&out).unwrap();
    let source = indoc! {r#"
        import decimal, sqlite3

        def untyped(x):
            return x

        print(untyped(sqlite3.connect(":memory:").execute("select 6 * 7").fetchone()[0]))
        print(decimal.Decimal("0.1") + decimal.Decimal("0.2"))
    "#};
    fs::write(dir.join("moved.py"), source).unwrap();
    // The second build replaces the binary and keeps the identical libraries.
    for _ in 0..2 {
        let output = support::ferropy(&dir)
            .args(["build", "--python-version", python, "-o"])
            .arg(&out)
            .arg("moved.py")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let binary = support::exe("moved");
    // Static builds ship one file. Windows adds libpython and the C runtime.
    let mut names: Vec<String> = fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| *name != binary)
        .collect();
    names.sort();
    if cfg!(windows) {
        let runtime = names.split_off(1);
        assert_eq!(names, [format!("python{}.dll", python.replace('.', ""))]);
        assert!(
            !runtime.is_empty() && runtime.iter().all(|name| name.starts_with("vcruntime")),
            "{runtime:?}"
        );
    } else {
        assert!(names.is_empty(), "{names:?}");
    }
    let binary = out.join(binary);
    let elsewhere = support::tempdir();
    let native = run(native(&binary).current_dir(elsewhere.path()));
    assert_same(python, &native, &cpython(python, &dir, "moved.py", &[]));
}
