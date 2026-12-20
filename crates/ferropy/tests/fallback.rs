// Programs the strict gate rejects run in the embedded interpreter and must
// behave as CPython runs them, on every supported release.

#[path = "fallback/mixed.rs"]
mod mixed;
mod support;

#[cfg(any(target_os = "linux", windows))]
use std::ffi::OsStr;
use std::{
    env,
    fmt::Write as _,
    fs, mem,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    thread,
    time::Duration,
};

use etcetera::BaseStrategy as _;
use indoc::{formatdoc, indoc};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

use support::{Program, per_release};

// The start methods each platform supports, its default first: forkserver
// on Linux since 3.14, spawn elsewhere. CPython defaults to spawn on macOS
// because fork is unsafe with the system frameworks, so fork stays out there.
const START_METHODS: &[&str] = if cfg!(target_os = "linux") {
    &["forkserver", "spawn", "fork"]
} else if cfg!(target_os = "macos") {
    &["spawn", "forkserver"]
} else {
    &["spawn"]
};

// Settings that CPython passes on to workers as interpreter flags: `-OO`,
// `-P`, `-W` and `-X dev`.
const FLAGS: &[(&str, &str)] = &[
    ("PYTHONOPTIMIZE", "2"),
    ("PYTHONSAFEPATH", "1"),
    ("PYTHONWARNINGS", "ignore::DeprecationWarning"),
    ("PYTHONDEVMODE", "1"),
];

// Distributions installed in a virtual environment: `tinypkg` imports
// `tinydep`, imports others only for type checkers, holds a module it never
// imports in Python 2 syntax, imports `typing_extensions` from a module its
// `RECORD` leaves out and reads data beside its `__file__`, `tinydep`
// declares its encoding and records a top-level `__main__.py`, nothing
// imports `unused`, `tinyns_a` and `tinyns_b` share a namespace package, and
// `mixed` ships a compiled copy of `mixed.mod` for another release beside
// its source, which the interpreter skips.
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

// Create a virtual environment in `dir/.venv` for `python` that holds the
// distributions in `tests/fixtures/packages/site`, and return its site-packages.
// `mixed` gains a compiled `mixed.mod` for Python 3.10 of garbage bytes.
fn venv(dir: &Path, python: &str) -> PathBuf {
    let venv = dir.join(".venv");
    let site = if cfg!(windows) {
        venv.join("Lib/site-packages")
    } else {
        venv.join(format!("lib/python{python}/site-packages"))
    };
    copy(&support::fixture("packages/site"), &site);
    let mut record = fs::read_to_string(site.join("mixed-1.0.dist-info/RECORD")).unwrap();
    let name = format!("mixed/mod{}", suffix("3.10"));
    fs::write(site.join(&name), b"\x7fgarbage").unwrap();
    writeln!(record, "{name},,").unwrap();
    fs::write(site.join("mixed-1.0.dist-info/RECORD"), record).unwrap();
    fs::write(
        venv.join("pyvenv.cfg"),
        formatdoc! {"
            home = {}
            version = {}.0
        ", dir.display(), python.trim_end_matches('t')},
    )
    .unwrap();
    site
}

// The first of the release's `importlib.machinery.EXTENSION_SUFFIXES`.
fn suffix(python: &str) -> String {
    let minor = python.trim_start_matches("3.");
    if cfg!(windows) {
        let arch = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "amd64"
        };
        format!(".cp3{minor}-win_{arch}.pyd")
    } else if cfg!(target_os = "macos") {
        format!(".cpython-3{minor}-darwin.so")
    } else {
        format!(".cpython-3{minor}-{}-linux-gnu.so", env::consts::ARCH)
    }
}

fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for entry in fs::read_dir(from).unwrap() {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &target);
        } else {
            fs::copy(&path, &target).unwrap();
        }
    }
}

// The binary in a command that unpacks it into the cache all tests share.
fn native(binary: &Path) -> Command {
    let mut command = Command::new(binary);
    command.env("FERROPY_CACHE_DIR", support::cache());
    command
}

// Each directory the binaries run with `cache` unpacked, with the paths of
// the files in it relative to it.
fn unpacked(cache: &Path) -> Vec<(PathBuf, Vec<String>)> {
    fn walk(dir: &Path, prefix: &str, files: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let name = format!("{prefix}{}", entry.file_name().to_str().unwrap());
            if entry.file_type().unwrap().is_dir() {
                walk(&entry.path(), &format!("{name}/"), files);
            } else {
                files.push(name);
            }
        }
    }
    let mut dirs: Vec<_> = fs::read_dir(cache.join("run"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|dir| dir.is_dir())
        .map(|dir| {
            let mut files = Vec::new();
            walk(&dir, "", &mut files);
            files.sort();
            (dir, files)
        })
        .collect();
    dirs.sort();
    dirs
}

// Build `program` in `dir` and return the binary.
fn build(dir: &Path, program: impl Into<Program>, python: &str) -> PathBuf {
    try_build(dir, program, python, &[]).unwrap_or_else(|error| panic!("{error}"))
}

// Build `program` in `dir` with the options `args` and return the binary,
// or the build's stderr if it fails. The build finds the Python environment
// of `dir`, not of the test run. The whole program runs from source: a
// mixed binary links CPython again for each program, and the `mixed` module
// covers most of those.
fn try_build(
    dir: &Path,
    program: impl Into<Program>,
    python: &str,
    args: &[&str],
) -> Result<PathBuf, String> {
    let (binary, warning) = try_build_with(dir, program, python, &["--backend", "source"], args)?;
    assert!(all_from_source(&warning), "{warning}");
    Ok(binary)
}

// Whether the build's warning says that every unit runs from source, as
// "all 4 of its 4 units" does.
fn all_from_source(warning: &str) -> bool {
    warning
        .split_once("so all ")
        .and_then(|(_, rest)| {
            rest.split_once(" units run from source in the embedded CPython interpreter")
        })
        .and_then(|(counts, _)| counts.split_once(" of its "))
        .is_some_and(|(source, total)| source == total)
}

// Build `program` as `try_build` does, but with the typed functions native,
// and check from the build's warning that `units` of them run from source,
// such as "2 of its 4", on 3.12 and later. 3.11 runs no native code.
fn build_natively(dir: &Path, program: impl Into<Program>, python: &str, units: &str) -> PathBuf {
    let (binary, warning) = try_build_with(dir, program, python, &["--backend", "auto"], &[])
        .unwrap_or_else(|error| panic!("{error}"));
    let expected = if python == "3.11" {
        let (_, total) = units.split_once(" of its ").unwrap();
        format!("so all {total} of its {total} units run from source in the embedded CPython")
    } else {
        format!("so {units} units run from source in the embedded CPython interpreter")
    };
    assert!(warning.contains(&expected), "{python}: {warning}");
    binary
}

// Build `program` with the backend options `backend` and the options
// `args`, and return the binary and the build's warning.
fn try_build_with(
    dir: &Path,
    program: impl Into<Program>,
    python: &str,
    backend: &[&str],
    args: &[&str],
) -> Result<(PathBuf, String), String> {
    let program = program.into();
    program.write(dir);
    let output = support::ferropy(dir)
        .env_remove("VIRTUAL_ENV")
        .env_remove("CONDA_PREFIX")
        .args(["build", "--python-version", python, program.entry()])
        .args(backend)
        .args(args)
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        return Err(error);
    }
    let stem = Path::new(program.entry())
        .file_stem()
        .unwrap()
        .to_str()
        .unwrap();
    Ok((dir.join(support::exe(stem)), error))
}

fn cpython(python: &str, dir: &Path, script: &str, args: &[&str]) -> Output {
    run(support::cpython(python)
        .current_dir(dir)
        .arg(script)
        .args(args))
}

// Run `command` to completion. A process pool that deadlocks is killed and
// fails with its stderr so far instead of hanging the test run.
fn run(command: &mut Command) -> Output {
    // Far above the seconds a run takes, so only a hang reaches it.
    const DEADLINE: Duration = Duration::from_mins(2);
    support::run_within(command, DEADLINE)
        .unwrap_or_else(|stderr| panic!("{command:?} ran past {DEADLINE:?}:\n{stderr}"))
}

// Remove and return the last line of stdout.
fn last_line(output: &mut Output) -> String {
    let stdout = String::from_utf8(mem::take(&mut output.stdout))
        .unwrap()
        .replace("\r\n", "\n");
    let (rest, last) = stdout
        .trim_end_matches('\n')
        .rsplit_once('\n')
        .unwrap_or(("", stdout.trim_end_matches('\n')));
    output.stdout = if rest.is_empty() {
        Vec::new()
    } else {
        format!("{rest}\n").into_bytes()
    };
    last.to_owned()
}

// Compare stdout, the exit status and the final stderr line.
fn assert_same(python: &str, native: &Output, expected: &Output) {
    assert_eq!(
        support::Outcome::of(native),
        support::Outcome::of(expected),
        "{python}: {}",
        String::from_utf8_lossy(&native.stderr)
    );
}

per_release!(free_threaded:
    runs_like_cpython,
    imports_like_cpython,
    keeps_the_working_directory_off_a_safe_path,
    follows_interpreter_settings,
    imports_an_entry_by_any_name,
    exports_the_c_api,
    exits_like_cpython,
    raises_like_cpython,
    threads_like_cpython,
    processes_like_cpython,
    keeps_worker_cache_after_chdir,
    runs_only_its_own_workers,
    runs_worker_commands_like_python_c,
    runs_from_another_directory,
    bundles_installed_packages,
    imports_only_what_runs,
    runs_extension_modules,
    includes_named_modules,
    checks_standard_library_includes,
    bundles_local_typing_extensions,
    unpacks_once,
    shares_the_standard_library,
    cleans_only_inactive_entries,
    archives_the_standard_library_reproducibly,
    builds_one_program_concurrently,
);
// Free-threaded builds run no native code.
per_release!(
    threads_natively_like_cpython,
    processes_natively_like_cpython
);
// Free-threaded CPython cannot run modules built for the stable ABI.
per_release!(runs_stable_abi_extension_modules);
#[cfg(target_os = "linux")]
per_release!(free_threaded: runs_with_non_utf8_paths);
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
]: runs_with_unpaired_surrogate_paths);
per_release!(["3.14" python_3_14]:
    ignores_files_beside_the_binary,
    reports_only_why_a_build_falls_back,
    unpacks_once_when_runs_race,
    rejects_unknown_includes,
    reports_a_cache_it_cannot_write,
    rejects_a_cache_that_splits_its_home,
    rejects_packages_left_out,
    rejects_modules_without_source,
    rejects_extension_modules_that_cannot_load,
    rejects_packages_of_another_release,
    rejects_source_it_cannot_read,
    rejects_installed_imports_of_program_modules,
);
#[cfg(unix)]
per_release!(["3.14" python_3_14]: rebuilds_a_running_binary, reuses_prelinked_interpreter);
#[cfg(target_os = "linux")]
per_release!(["3.14" python_3_14]: strips_the_host);
#[cfg(unix)]
per_release!(free_threaded_only: follows_a_free_threaded_environment);
#[cfg(unix)]
per_release!(["3.14t" python_3_14t]: rejects_stable_abi_extension_modules);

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

// A module that shadows the standard library, a namespace package, a
// module that imports the entry file by name, a module imported only in a
// class body, and a package named like the standard library's directory.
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

fn exits_like_cpython(python: &str) {
    let dir = support::test_dir();
    let exits: &[(&str, &str)] = &[(
        "exits.py",
        indoc! {"
            import sys
            print('bye')
            sys.exit(3)
        "},
    )];
    let native = run(&mut native(&build(&dir, exits, python)));
    assert_same(python, &native, &cpython(python, &dir, exits[0].0, &[]));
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

// Threads that share a list and a dict under a lock, a thread pool, and a
// loop that waits for another thread.
fn threads_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("fallback/threads", "threads.py");
    threads(python, &dir, &program, &build(&dir, &program, python));
}

// The same with `square` and `wait` native, where the waiting loop must
// give up the GIL for the other thread to run. Only `work`, which takes an
// untyped argument, and the top level run from source.
fn threads_natively_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("fallback/threads", "threads.py");
    // The count proves that the other units run natively. Update it when
    // the fixture's functions change.
    let binary = build_natively(&dir, &program, python, "2 of its 4");
    threads(python, &dir, &program, &binary);
}

fn threads(python: &str, dir: &Path, program: &Program, binary: &Path) {
    let native = run(&mut native(binary));
    assert_same(python, &native, &cpython(python, dir, program.entry(), &[]));
}

// Process pools and a process under the start method the first argument
// names. Each worker reports the name its main module runs under, which
// differs between fork and the methods that start the binary again, and
// whether it imported site. The last line shows that the program and its
// workers leave out user site-packages.
fn processes_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("fallback/processes", "processes.py");
    processes(python, &dir, &program, &build(&dir, &program, python));
}

// The same with `cube` native in the workers. Only `square` and
// `no_user_site`, which carry no annotations, and the top level run from
// source.
fn processes_natively_like_cpython(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("fallback/processes", "processes.py");
    // The count proves that the other units run natively. Update it when
    // the fixture's functions change.
    let binary = build_natively(&dir, &program, python, "3 of its 4");
    processes(python, &dir, &program, &binary);
}

fn processes(python: &str, dir: &Path, program: &Program, binary: &Path) {
    for env in [&[], FLAGS] {
        for method in START_METHODS {
            let mut native = run(native(binary).arg(method).envs(env.iter().copied()));
            let mut expected = run(support::cpython(python)
                .current_dir(dir)
                .args([program.entry(), method])
                .envs(env.iter().copied()));
            assert_eq!(
                last_line(&mut native),
                "no_user_site 1 1",
                "{python} {method}"
            );
            assert_eq!(
                last_line(&mut expected),
                "no_user_site 0 0",
                "{python} {method}"
            );
            assert_same(&format!("{python} {method} {env:?}"), &native, &expected);
        }
    }
}

// A spawned worker inherits the parent's cache even if the same relative
// path names a regular file in its new working directory.
fn keeps_worker_cache_after_chdir(python: &str) {
    let dir = support::test_dir();
    let program: &[(&str, &str)] = &[(
        "worker.py",
        indoc! {"
            import multiprocessing, os

            def report():
                print(os.environ['FERROPY_CACHE_DIR'], 'FERROPY_WORKER_CACHE' in os.environ)

            if __name__ == '__main__':
                report()
                os.chdir('elsewhere')
                worker = multiprocessing.get_context('spawn').Process(target=report)
                worker.start()
                worker.join()
                raise SystemExit(worker.exitcode)
        "},
    )];
    let binary = build(&dir, program, python);
    fs::create_dir(dir.join("elsewhere")).unwrap();
    fs::write(dir.join("elsewhere/cache"), b"").unwrap();
    let native = run(native(&binary)
        .current_dir(&dir)
        .env("FERROPY_CACHE_DIR", "cache"));
    let expected = run(support::cpython(python)
        .current_dir(&dir)
        .arg(program[0].0)
        .env("FERROPY_CACHE_DIR", "cache"));
    assert_same(python, &native, &expected);
}

// A worker's command line reaches the program as its arguments unless this
// binary set the token, and only `multiprocessing`'s commands run as `-c`.
fn runs_only_its_own_workers(python: &str) {
    let dir = support::test_dir();
    let echo: &[(&str, &str)] = &[(
        "echo.py",
        indoc! {"
            import sys
            print(sys.argv[1:], 'site' in sys.modules, sys.flags.no_site)
        "},
    )];
    let binary = dunce::canonicalize(build(&dir, echo, python)).unwrap();
    let spawn = [
        "-s",
        "-c",
        "from multiprocessing.spawn import spawn_main; spawn_main(tracker_fd=5, pipe_handle=7)",
        "--multiprocessing-fork",
    ];
    let command = ["-c", "print('interpreter')"];
    let elsewhere = dir.join("elsewhere");
    for (args, token) in [
        (&spawn[..], None),
        (&spawn[..], Some(elsewhere.as_path())),
        (&command[..], Some(binary.as_path())),
    ] {
        let mut native = native(&binary);
        // Using a worker's cache for these invocations would try to
        // unpack the archive under a regular file.
        native
            .args(args)
            .env_remove("FERROPY_WORKER")
            .env("FERROPY_WORKER_CACHE", &binary);
        if let Some(token) = token {
            native.env("FERROPY_WORKER", token);
        }
        let native = run(&mut native);
        assert_same(python, &native, &cpython(python, &dir, echo[0].0, args));
    }
}

// A worker runs its command as `python -c` does, from the working directory,
// which comes first on `sys.path`. The program passes `-s` on, where
// CPython's workers get no flag.
fn runs_worker_commands_like_python_c(python: &str) {
    let dir = support::test_dir();
    let program: &[(&str, &str)] = &[(
        "program.py",
        indoc! {"
            def untyped(x):
                return x

            print(untyped('program'))
        "},
    )];
    let binary = dunce::canonicalize(build(&dir, program, python)).unwrap();
    let args = [
        "-c",
        "from multiprocessing.resource_tracker import main;main(-1) if 0 else exec(\
         \"import os, sys\\nprint(repr(sys.path[0]), sys.argv, os.getcwd(), \
         'site' in sys.modules, sys.flags.no_site)\\nprint('no_user_site', \
         sys.flags.no_user_site)\")",
        "extra",
    ];
    let mut native = run(native(&binary)
        .current_dir(&dir)
        .arg("-s")
        .args(args)
        .env("FERROPY_WORKER", &binary));
    let mut expected = run(support::cpython(python).current_dir(&dir).args(args));
    assert_eq!(last_line(&mut native), "no_user_site 1", "{python}");
    assert_eq!(last_line(&mut expected), "no_user_site 0", "{python}");
    assert!(String::from_utf8_lossy(&native.stdout).starts_with("'' "));
    assert_same(&format!("{python} worker"), &native, &expected);
}

// Files that redirect an installed Python's imports, placed beside the
// binary and one directory up, `PYTHONPATH` and `PYTHONPLATLIBDIR` leave the
// program's imports alone: every entry of `sys.path` lies in the directory
// it runs from, and extension modules such as `_sqlite3` still load.
fn ignores_files_beside_the_binary(python: &str) {
    let dir = support::test_dir();
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let probe: &[(&str, &str)] = &[(
        "probe.py",
        indoc! {"
            import os, sqlite3, sys
            print(
                sys.path[0] == os.path.dirname(__file__),
                all(path.startswith(sys.prefix) for path in sys.path[1:]),
            )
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
    let output = native(&binary)
        .env("PYTHONPATH", &*dir)
        .env("PYTHONPLATLIBDIR", "lib64")
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "True True\n",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// A fallback build points to `ferropy check`, with the input quoted for the
// shell, instead of printing the strict report. A failed one prints only its
// own error.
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
        import tkinter
    "});
    assert!(!succeeded, "{error}");
    assert_eq!(error.matches("error[").count(), 1, "{error}");
}

// A program that prints `hello`, which the strict gate rejects.
const HELLO: &str = indoc! {"
    def untyped(x):
        return x

    print(untyped('hello'))
"};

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

// The archives of the standard library that this version of ferropy keeps
// beside the `CPython` build of `python`, in the cache that builds in `dir`
// share, as ferropy finds it.
fn stdlib_archives(dir: &Path, python: &str) -> Vec<PathBuf> {
    let cache = env::var_os("FERROPY_CACHE_DIR")
        .filter(|cache| !cache.is_empty())
        .map_or_else(
            || {
                etcetera::choose_base_strategy()
                    .unwrap()
                    .cache_dir()
                    .join("ferropy")
            },
            |cache| dir.join(cache),
        );
    let Ok(builds) = fs::read_dir(cache.join("python")) else {
        return Vec::new();
    };
    let prefix = format!("stdlib-{}-", env!("CARGO_PKG_VERSION"));
    let (version, free_threaded) = python
        .strip_suffix('t')
        .map_or((python, false), |version| (version, true));
    let mut archives = Vec::new();
    for build in builds {
        let build = build.unwrap().path();
        let name = build.file_name().unwrap().to_string_lossy().into_owned();
        if !build.is_dir()
            || !name.starts_with(&format!("cpython-{version}."))
            || name.contains("freethreaded") != free_threaded
        {
            continue;
        }
        for file in fs::read_dir(&build).unwrap() {
            let file = file.unwrap().path();
            let name = file.file_name().unwrap().to_string_lossy();
            if name.starts_with(&prefix) && name.ends_with(".zip") {
                archives.push(file);
            }
        }
    }
    archives
}

// A file that the test removes from a shared directory even if it fails.
// Tests of one release may run at once, so another may remove it first.
struct Stray(PathBuf);

impl Drop for Stray {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

// The standard library's archive depends only on the `CPython` build, not
// on the pycs that runs of its interpreter leave in it.
fn archives_the_standard_library_reproducibly(python: &str) {
    let dir = support::test_dir();
    let write = || {
        for archive in stdlib_archives(&dir, python) {
            // A concurrent build may have removed it first.
            let _ = fs::remove_file(archive);
        }
        build(&dir, [("hello.py", HELLO)], python);
        // Another checkout's ferropy may keep its own archive there, and
        // its test may remove one at any time, but this build wrote the
        // newest. One that the other checkout writes just after this build
        // makes the test fail falsely, which is rare enough to accept.
        let archive = stdlib_archives(&dir, python)
            .into_iter()
            .filter_map(|archive| {
                let modified = fs::metadata(&archive).ok()?.modified().ok()?;
                Some((modified, archive))
            })
            .max()
            .expect("the build keeps no standard library archive")
            .1;
        let bytes = fs::read(&archive).unwrap();
        (bytes, archive)
    };
    let (first, archive) = write();
    let build = archive.parent().unwrap();
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(build.join("python/PYTHON.json")).unwrap()).unwrap();
    let cache = build
        .join("python")
        .join(metadata["python_paths"]["stdlib"].as_str().unwrap())
        .join("__pycache__");
    fs::create_dir_all(&cache).unwrap();
    let tag = metadata["python_implementation_cache_tag"]
        .as_str()
        .unwrap();
    let stray = Stray(cache.join(format!("ferropy_test_stray.{tag}.pyc")));
    fs::write(&stray.0, b"stray").unwrap();
    let second = write().0;
    drop(stray);
    assert!(
        second == first,
        "{python}: the standard library archives differ"
    );
}

// Linux permits non-UTF-8 filenames. APFS requires valid UTF-8.
#[cfg(target_os = "linux")]
fn runs_with_non_utf8_paths(python: &str) {
    use std::os::unix::ffi::OsStrExt as _;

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
    use std::{ffi::OsString, os::windows::ffi::OsStringExt as _};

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

// Run a program with the cache in `cache` and then as the binary renamed to
// `binary`, both in the test directory, as CPython runs it. A spawn worker
// starts from the binary and, with `FERROPY_CACHE_DIR` gone, shares the
// parent's `sys.prefix` only if it inherits the cache path.
#[cfg(any(target_os = "linux", windows))]
fn runs_from_paths(python: &str, cache: &OsStr, binary: &OsStr) {
    let dir = support::test_dir();
    let source = indoc! {"
        import multiprocessing, os, sys
        import helper

        def probe(prefix):
            paths = (sys.executable, sys._base_executable, __file__)
            return [os.path.isfile(path) for path in paths], sys.prefix == prefix

        if __name__ == '__main__':
            for path in (sys.argv[0], sys.executable, sys._base_executable, __file__):
                print(os.path.isfile(path))
            os.environ.pop('FERROPY_CACHE_DIR', None)
            with multiprocessing.get_context('spawn').Pool(1) as pool:
                print(pool.apply(probe, (sys.prefix,)))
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

    let renamed = dir.join(binary);
    fs::rename(built, &renamed).unwrap();
    let output = run(native(&renamed).env("FERROPY_CACHE_DIR", &cache));
    assert_same(python, &output, &expected);

    // Under `PYTHONSAFEPATH`, the binary still puts its bundled `program/`
    // directory first on `sys.path`, which holds the cache path. `python
    // paths.py` cannot import `helper` under the variable, so there is no
    // CPython run to compare with.
    let output = run(native(&renamed)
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

// The first run unpacks the program, and later runs reuse its files. A
// directory that a cache cleaner emptied, keeping its subdirectories, as
// CI caches do, unpacks again.
fn unpacks_once(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let cache = dir.join("cache");
    let modified = || {
        let [(unpacked, _)] = &unpacked(&cache)[..] else {
            panic!("the binary unpacks into more than one directory");
        };
        fs::metadata(unpacked.join("program/__main__.py"))
            .unwrap()
            .modified()
            .unwrap()
    };
    let mut first = None;
    for _ in 0..2 {
        let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            "hello\n"
        );
        assert_eq!(*first.get_or_insert_with(modified), modified());
    }
    let [(unpacked, files)] = &unpacked(&cache)[..] else {
        panic!("the binary unpacks into more than one directory");
    };
    for file in files {
        fs::remove_file(unpacked.join(file)).unwrap();
    }
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "hello\n"
    );
}

// Two different programs can start together with an empty cache. Losing
// only the shared interpreter home should not invalidate either program.
fn shares_the_standard_library(python: &str) {
    let dir = support::test_dir();
    let cache = dir.join("cache");
    let programs = [
        ("one.py", HELLO),
        (
            "two.py",
            indoc! {"
                def untyped(value):
                    return value

                print(untyped(2))
            "},
        ),
    ];
    let runs = programs.map(|entry| {
        let binary = build(&dir, [entry], python);
        let expected = cpython(python, &dir, entry.0, &[]);
        (binary, expected)
    });
    let start = |path: &Path| {
        let mut command = native(path);
        command.env("FERROPY_CACHE_DIR", &cache);
        thread::spawn(move || run(&mut command))
    };
    let children = runs.each_ref().map(|(binary, _)| start(binary));
    for (child, (_, expected)) in children.into_iter().zip(&runs) {
        assert_same(python, &child.join().unwrap(), expected);
    }
    let homes = || {
        fs::read_dir(cache.join("stdlib"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect::<Vec<_>>()
    };
    let [home] = &homes()[..] else {
        panic!("expected one shared standard library")
    };
    let programs = unpacked(&cache);
    assert_eq!(programs.len(), 2);
    for (path, _) in &programs {
        assert!(!path.join("lib").exists() && !path.join("Lib").exists());
    }
    fs::remove_dir_all(home).unwrap();
    for (binary, expected) in runs {
        assert_same(python, &start(&binary).join().unwrap(), &expected);
        assert!(home.join(".complete").is_file());
    }
    assert_eq!(unpacked(&cache), programs);
}

// An older host may still be running without holding a shared lock.
#[test]
fn clean_preserves_unmanaged_entries() {
    #[cfg(unix)]
    use std::os::unix::fs as unix_fs;

    let dir = support::test_dir();
    let legacy = dir.join("run").join("a".repeat(64));
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.with_extension("lock"), "").unwrap();
    fs::write(legacy.join(".complete"), "").unwrap();
    let unrelated = dir.join("stdlib").join("b".repeat(64));
    fs::create_dir_all(&unrelated).unwrap();
    fs::write(unrelated.join(".complete"), "ferropy-1").unwrap();
    #[cfg(unix)]
    unix_fs::symlink(
        legacy.with_extension("lock"),
        unrelated.with_extension("lock"),
    )
    .unwrap();
    let result = support::stdout(
        support::ferropy(&dir)
            .env("FERROPY_CACHE_DIR", ".")
            .arg("clean"),
    );
    assert_eq!(result.trim(), "Removed 0 cache entries");
    assert!(legacy.join(".complete").is_file());
    assert!(unrelated.join(".complete").is_file());
}

// An active binary still needs its program and its shared interpreter for
// late imports. Another program using that interpreter can be cleaned.
fn cleans_only_inactive_entries(python: &str) {
    use std::io::{BufRead as _, BufReader};

    let dir = support::test_dir();
    let cache = dir.join("cache");
    let clean = || {
        support::stdout(
            support::ferropy(&dir)
                .env("FERROPY_CACHE_DIR", &cache)
                .arg("clean"),
        )
    };
    assert_eq!(clean().trim(), "Removed 0 cache entries");
    for name in ["python", "target", "run/unrelated"] {
        fs::create_dir_all(cache.join(name)).unwrap();
    }
    let idle = build(&dir, [("hello.py", HELLO)], python);
    let run_idle = || run(native(&idle).env("FERROPY_CACHE_DIR", &cache));
    let expected = cpython(python, &dir, "hello.py", &[]);
    assert_same(python, &run_idle(), &expected);
    let program = [
        (
            "waits.py",
            indoc! {"
                import sys
                print('ready', flush=True)
                sys.stdin.read()
                import fractions, later
                print(fractions.Fraction(later.VALUE, 2))
            "},
        ),
        ("later.py", "VALUE = 3\n"),
    ];
    let active = build(&dir, program, python);
    let mut child = native(&active)
        .env("FERROPY_CACHE_DIR", &cache)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert_eq!(lines.next().unwrap().unwrap(), "ready");
    assert_eq!(clean().trim(), "Removed 1 cache entry");
    drop(child.stdin.take());
    assert_eq!(lines.next().unwrap().unwrap(), "3/2");
    assert!(child.wait().unwrap().success());
    assert_eq!(clean().trim(), "Removed 2 cache entries");
    assert_eq!(clean().trim(), "Removed 0 cache entries");
    for name in ["python", "target", "run/unrelated"] {
        assert!(cache.join(name).is_dir());
    }
    assert_same(python, &run_idle(), &expected);
}

// Builds that run together each copy out the binary of the source they
// read. Sources with the same stem share `.ferropy/app`, where each build
// writes its binary before copying it to `-o`. Two builds rarely overlap
// there, while eight often do without the build lock.
fn builds_one_program_concurrently(python: &str) {
    let dir = support::test_dir();
    let build = |index| {
        let input = format!("app.{index}");
        let name = format!("app{index}");
        let source = formatdoc! {"
            def untyped(x):
                return x

            print(untyped('{name}'))
        "};
        fs::write(dir.join(&input), source).unwrap();
        let output = dir.join(support::exe(&name));
        let build = support::ferropy(&dir)
            .env_remove("VIRTUAL_ENV")
            .env_remove("CONDA_PREFIX")
            .args(["build", "--python-version", python])
            .args([&input, "-o"])
            .arg(&output)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        (build, input, output)
    };
    let builds: Vec<_> = (0..8).map(build).collect();
    for (build, input, output) in builds {
        let build = build.wait_with_output().unwrap();
        assert!(
            build.status.success(),
            "{python}: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        let native = run(&mut native(&output));
        assert_same(python, &native, &cpython(python, &dir, &input, &[]));
    }
}

// A binary that cannot unpack into its cache names the directory. The
// message is checked for a fragment because it holds the test's path.
fn reports_a_cache_it_cannot_write(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let cache = dir.join("cache");
    fs::write(&cache, "").unwrap();
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        error.starts_with(&format!(
            "Fatal Python error: cannot unpack the program into {}",
            cache.join("run").display()
        )),
        "{error}"
    );
}

// A cache whose path holds the separator of CPython's home, which CPython
// would split into two directories, fails the run instead. The message is
// checked for a fragment because it holds the test's path.
fn rejects_a_cache_that_splits_its_home(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let separator = if cfg!(windows) { ";" } else { ":" };
    let cache = dir.join(format!("cache{separator}one"));
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        error.starts_with(&format!(
            "Fatal Python error: the cache directory {} holds `{separator}`",
            cache.display()
        )),
        "{error}"
    );
    assert!(!cache.exists());
}

// Runs that start together on an empty cache all run the program and leave
// one copy of it, as do runs that find a copy without its marker.
fn unpacks_once_when_runs_race(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let cache = dir.join("cache");
    let race = || {
        let runs: Vec<_> = (0..8)
            .map(|_| {
                let mut command = native(&binary);
                command.env("FERROPY_CACHE_DIR", &cache);
                thread::spawn(move || run(&mut command))
            })
            .collect();
        for output in runs {
            let output = output.join().unwrap();
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
                "hello\n",
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let [(unpacked, _)] = &unpacked(&cache)[..] else {
            panic!("the runs unpack into more than one directory");
        };
        unpacked.clone()
    };
    let unpacked = race();
    fs::remove_file(unpacked.join(".complete")).unwrap();
    race();
}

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

    let other = if python == "3.14t" { "3.15" } else { "3.14" };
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

// A program that imports an extension module, which links a library its
// distribution vendors, reads its package data and lists its entry points.
// The extension module has a source file of the same name beside it, which
// the interpreter skips.
const EXTENSION: &[(&str, &str)] = &[(
    "extension.py",
    indoc! {r#"
        import importlib.metadata, importlib.resources, os
        import fixture
        from fixture import _native

        def untyped(x):
            return x

        print(untyped(fixture.add(2, 40)), _native.add(1, 2))
        print(importlib.resources.files("fixture").joinpath("data.txt").read_text().strip())
        print([entry.name for entry in importlib.metadata.entry_points(group="fixture.plugins")])
        print(os.path.basename(_native.__file__))
    "#},
)];

// Where the platform's wheel repair tool puts the helper library that the
// extension module links.
const HELPER: &str = if cfg!(windows) {
    "fixture.libs/fixture_helper.dll"
} else if cfg!(target_os = "macos") {
    "fixture/.dylibs/libfixture_helper.dylib"
} else {
    "fixture.libs/libfixture_helper.so"
};

// Build the extension module in `tests/fixtures/extensions` against
// `python` with the `features` of its crate, for the stable ABI with `abi3`,
// and install it in `site` as the distribution in
// `tests/fixtures/extensions/site`, with the helper library where the
// platform's wheel repair tool puts it. Each release and set of features
// keeps its own target directory across runs.
fn install_extension(dir: &Path, site: &Path, python: &str, features: &[&str]) {
    let sources = dir.join("extensions");
    copy(&support::fixture("extensions"), &sources);
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    fs::copy(workspace, sources.join("Cargo.lock")).unwrap();
    let abi3 = features.contains(&"abi3");
    let target = Path::new(env!("CARGO_TARGET_TMPDIR")).join(
        ["extensions/", python]
            .into_iter()
            .chain(features.iter().flat_map(|feature| ["-", feature]))
            .collect::<String>(),
    );
    let interpreter =
        support::stdout(support::cpython(python).args(["-c", "import sys; print(sys.executable)"]));
    let cargo = |package: &str, args: &[&str]| {
        support::stdout(
            Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
                .current_dir(&sources)
                .env("CARGO_TARGET_DIR", &target)
                .env("CARGO_NET_OFFLINE", "true")
                .env("PYO3_PYTHON", interpreter.trim_end())
                .env("FIXTURE_HELPER_DIR", target.join("debug"))
                .args(["build", "--quiet", "--package", package])
                .args(args),
        );
    };
    cargo("fixture-helper", &[]);
    cargo("fixture-native", &["--features", &features.join(",")]);
    let library = |name: &str| {
        target.join("debug").join(format!(
            "{}{name}{}",
            env::consts::DLL_PREFIX,
            env::consts::DLL_SUFFIX
        ))
    };
    let extension = match (abi3, cfg!(windows)) {
        (false, _) => suffix(python),
        (true, true) => ".pyd".to_owned(),
        (true, false) => ".abi3.so".to_owned(),
    };
    let native = format!("fixture/_native{extension}");
    copy(&support::fixture("extensions/site"), site);
    for (from, to) in [
        (library("fixture_native"), native.as_str()),
        (library("fixture_helper"), HELPER),
    ] {
        let to = site.join(to);
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        fs::copy(from, to).unwrap();
    }
    let record = site.join("fixture-1.0.dist-info/RECORD");
    let mut lines = fs::read_to_string(&record).unwrap();
    for path in [native.as_str(), HELPER] {
        writeln!(lines, "{path},,").unwrap();
    }
    fs::write(record, lines).unwrap();
}

// An imported extension module runs in the binary as in CPython, with the
// library it links and the files of its distribution.
fn runs_extension_modules(python: &str) {
    runs_extension(&support::test_dir(), python, &[]);
}

// An extension module for the stable ABI runs as in CPython. On Windows it
// imports python3.dll, which the build places beside the binary only then.
fn runs_stable_abi_extension_modules(python: &str) {
    let dir = support::test_dir();
    let binary = runs_extension(&dir, python, &["abi3"]);
    assert_eq!(
        binary.with_file_name("python3.dll").exists(),
        cfg!(windows),
        "{python}"
    );
}

// Free-threaded CPython 3.14 lists `.abi3.so` among its suffixes, but a
// module built for the stable ABI assumes the object layout of the default
// build. Python 3.15 lists `.abi3t.so` instead, so there the import finds
// the fixture's `_native.py`, and Windows names such modules `.pyd` as it
// does every other.
fn rejects_stable_abi_extension_modules(python: &str) {
    let dir = support::test_dir();
    let (site, build) = rejected(&dir, "abi3", python, python, "import fixture");
    install_extension(&dir, &site, python, &["abi3"]);
    let error = build();
    assert!(
        error.contains(
            "importing `fixture`, which needs `_native.abi3.so`, a compiled extension \
             module for the stable ABI, which free-threaded CPython cannot run, in a program \
             that runs in the embedded interpreter is not supported"
        ),
        "{error}"
    );
}

// Build `EXTENSION` with the extension module built with `features`, run
// it as CPython does, and return the binary.
fn runs_extension(dir: &Path, python: &str, features: &[&str]) -> PathBuf {
    let site = venv(dir, python);
    install_extension(dir, &site, python, features);
    let binary = build(dir, EXTENSION, python);
    let native = run(&mut native(&binary));
    let expected = run(support::cpython(python)
        .current_dir(dir)
        .env("PYTHONPATH", &site)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .arg(EXTENSION[0].0));
    assert_same(python, &native, &expected);
    binary
}

// An extension module that cannot load in the embedded interpreter fails
// the build: one that calls a function of the C API the release lacks, one
// whose distribution leaves out a library it loads, one that defines no
// function to initialize it, and ones that source later on the search path
// or a directory without `__init__` would otherwise hide. Each report is
// checked for a fragment because it holds the test's path.
fn rejects_extension_modules_that_cannot_load(python: &str) {
    let dir = support::test_dir();
    let native = format!("fixture/_native{}", suffix(python));
    // Windows links an extension module against libpython's import library,
    // so a function that no release exports fails the module's own build.
    if cfg!(unix) {
        let (site, build) = rejected(&dir, "unexported", python, python, "import fixture");
        install_extension(&dir, &site, python, &["unexported"]);
        let error = build();
        assert!(
            error.contains(&format!(
                "importing `fixture`, which needs `{native}`, a compiled extension module that \
                 needs `PyFixture_Unexported`, which this Python release does not provide, in a \
                 program that runs in the embedded interpreter is not supported"
            )),
            "{error}"
        );
    }

    let (site, build) = rejected(&dir, "unshipped", python, python, "import fixture");
    install_extension(&dir, &site, python, &[]);
    fs::remove_file(site.join(HELPER)).unwrap();
    let needed = if cfg!(windows) {
        "fixture_helper.dll"
    } else if cfg!(target_os = "macos") {
        "@rpath/libfixture_helper.dylib"
    } else {
        "libfixture_helper.so"
    };
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fixture`, which needs the shared library `{needed}`, which `{native}` \
             loads and its distribution does not ship, in a program that runs in the embedded \
             interpreter is not supported"
        )),
        "{error}"
    );

    // CPython looks up the function that initializes a module by the
    // module's name, here in a shared library that defines none.
    let (site, build) = rejected(&dir, "uninitialized", python, python, "import fixture");
    install_extension(&dir, &site, python, &[]);
    fs::copy(site.join(HELPER), site.join(&native)).unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fixture`, which needs `{native}`, a compiled extension module that does \
             not define `PyInit__native`, in a program that runs in the embedded interpreter is \
             not supported"
        )),
        "{error}"
    );

    // An extension module that one installed module imports in a function
    // and another imports as it runs must load. The report is checked for a
    // fragment because its reason depends on the platform's binary format.
    let (site, build) = rejected(&dir, "eager", python, python, "import wrap, eager");
    fs::write(site.join("wrap.py"), "def f():\n    import fastext\n").unwrap();
    fs::write(site.join("eager.py"), "import fastext\n").unwrap();
    let fastext = format!("fastext{}", suffix(python));
    fs::write(site.join(&fastext), "").unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `eager`, which needs `{fastext}`, which "
        )),
        "{error}"
    );

    // An extension module in the program's directory wins over source of
    // the same name installed later on the search path.
    let (site, build) = rejected(&dir, "earlier", python, python, "import fastfirst");
    fs::write(site.join("fastfirst.py"), "").unwrap();
    let fastfirst = format!("fastfirst{}", suffix(python));
    fs::write(dir.join("earlier").join(&fastfirst), "").unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fastfirst`, which needs `{fastfirst}`, which has an extension module's \
             name but is no shared library, in a program that runs in the embedded interpreter \
             is not supported"
        )),
        "{error}"
    );

    // An extension module wins over a directory of the same name without
    // `__init__`, which would otherwise be a namespace package.
    let (site, build) = rejected(&dir, "namespace", python, python, "import fastns");
    fs::create_dir_all(site.join("fastns")).unwrap();
    fs::write(site.join("fastns/data.txt"), "").unwrap();
    let fastns = format!("fastns{}", suffix(python));
    fs::write(site.join(&fastns), "").unwrap();
    let error = build();
    assert!(
        error.contains(&format!(
            "importing `fastns`, which needs `{fastns}`, which has an extension module's name \
             but is no shared library, in a program that runs in the embedded interpreter is not \
             supported"
        )),
        "{error}"
    );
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

// An `--include` that names no module, even one the program imports where
// it handles the failure, or a standard library package the archive leaves
// out, fails the build. The report is checked for a fragment because its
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
    let rejection =
        |name| try_build(&dir, [("app.py", program)], python, &["--include", name]).unwrap_err();
    insta::assert_snapshot!(rejection("nosuch"), @"error[unresolved-import]: `--include nosuch` without such a module in the program, its Python environment or the standard library is not supported");
    insta::assert_snapshot!(rejection("nosuch.module"), @"error[unresolved-import]: `--include nosuch.module` without such a module in the program, its Python environment or the standard library is not supported");
    insta::assert_snapshot!(rejection("tkinter"), @"error[unsupported-syntax]: `--include tkinter` in a program that runs in the embedded interpreter is not supported");
}

// A virtual environment for `installed` in `dir/name`, its site-packages,
// and a build there of `program` for `python` that must fail, returning its
// error. Callers check the error for a fragment instead of pinning it,
// because it names the release and the temporary environment.
fn rejected<'a>(
    dir: &Path,
    name: &str,
    installed: &str,
    python: &'a str,
    program: &str,
) -> (PathBuf, impl FnOnce() -> String + 'a) {
    let dir = dir.join(name);
    let site = venv(&dir, installed);
    let program = formatdoc! {"
        {program}

        def f(x):
            return x
    "};
    (site, move || {
        try_build(&dir, [("app.py", program.as_str())], python, &[]).unwrap_err()
    })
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
    let other = if python == "3.13" { "3.14" } else { "3.13" };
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
    let (_, build) = rejected(&dir, "shadowed", python, python, "import tinypkg");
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

// The host and each mixed program run the build script in different Cargo
// packages. Changing the native body should relink only the program.
#[cfg(unix)]
fn reuses_prelinked_interpreter(python: &str) {
    let dir = support::test_dir();
    build(&dir, [("hello.py", HELLO)], python);
    let objects = || {
        let mut found = Vec::new();
        for host in fs::read_dir(support::target().join("ferropy/hosts")).unwrap() {
            let host = host.unwrap();
            let name = host.file_name();
            let name = name.to_string_lossy();
            if !host.path().is_dir()
                || !name.starts_with(&format!("cpython-{python}."))
                || name.contains("freethreaded")
            {
                continue;
            }
            for file in fs::read_dir(host.path()).unwrap() {
                let file = file.unwrap();
                if file.path().extension().is_some_and(|ext| ext == "o") {
                    found.push((file.path(), file.metadata().unwrap().modified().unwrap()));
                }
            }
        }
        found.sort();
        found
    };
    let initial = objects();
    assert!(!initial.is_empty(), "host did not prelink CPython");
    for increment in [1, 2] {
        let source = formatdoc! {"
            def add(x: int) -> int:
                return x + {increment}

            def untyped(x):
                return x

            print(untyped(add(40)))
        "};
        let binary = build_natively(&dir, [("add.py", source.as_str())], python, "2 of its 3");
        assert_same(
            python,
            &run(&mut native(&binary)),
            &cpython(python, &dir, "add.py", &[]),
        );
        assert_eq!(objects(), initial);
    }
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
