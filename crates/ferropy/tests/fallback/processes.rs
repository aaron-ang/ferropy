use super::common::START_METHODS;
use std::{fs, path::Path};

use indoc::indoc;

use crate::support::{self, Program, per_release};

use super::common::{FLAGS, assert_same, build, build_natively, cpython, last_line, native, run};

per_release!(free_threaded:
    threads_like_cpython,
    processes_like_cpython,
    keeps_worker_cache_after_chdir,
    runs_only_its_own_workers,
    runs_worker_commands_like_python_c,
);

// Free-threaded builds run no native code.
per_release!(
    threads_natively_like_cpython,
    processes_natively_like_cpython,
);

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
// IDLE's shell needs no token, but does need a binary that has IDLE.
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
    let shell = ["-c", "__import__('idlelib.run').run.main(False)", "5"];
    let elsewhere = dir.join("elsewhere");
    for (args, token) in [
        (&spawn[..], None),
        (&shell[..], None),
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
