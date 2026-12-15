// Programs the strict gate rejects run in the embedded interpreter and must
// behave as CPython runs them, on every supported release. Only Linux has
// an embedded interpreter so far.

#![cfg(target_os = "linux")]

mod support;

use std::{
    fs,
    io::{BufRead as _, BufReader},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use indoc::indoc;

// A program's modules by path, entry file first.
type Files<'a> = [(&'a str, &'a str)];

// Untyped code, the standard library, C extension modules and a module of
// the program's own.
const PROGRAM: &Files = &[
    (
        "program.py",
        indoc! {r#"
            import collections, decimal, hashlib, json, sqlite3, sys
            from helper import double

            def untyped(x):
                return x * 2

            counts = collections.Counter("abracadabra")
            print(json.dumps({"a": [1, 2]}), untyped(21), double(4))
            print(counts.most_common(2), decimal.Decimal("1.1") * 3)
            print(hashlib.sha256(b"x").hexdigest()[:12])
            print(sqlite3.connect(":memory:").execute("select 1 + 1").fetchone())
            print(sys.argv[1:], __name__)
        "#},
    ),
    (
        "helper.py",
        indoc! {"
            def double(x: int) -> int:
                return x * 2
        "},
    ),
];

// A module that shadows the standard library, a namespace package, and a
// module that imports the entry file by name.
const LAYOUT: &Files = &[
    (
        "layout.py",
        indoc! {r#"
            import queue
            from utils import helpers
            import shared

            def untyped(x):
                return x

            VALUE = "entry"
            if __name__ == "__main__":
                print(queue.NAME, untyped(helpers.VALUE), shared.entry())
        "#},
    ),
    ("queue.py", "NAME = 'local queue'\n"),
    ("utils/helpers.py", "VALUE = 7\n"),
    (
        "shared.py",
        indoc! {"
            def entry():
                import layout
                return layout.VALUE, layout.__name__
        "},
    ),
];

// Threads that share a list and a dict under a lock, and a thread pool.
const THREADS: &Files = &[(
    "threads.py",
    indoc! {"
        import threading
        from concurrent.futures import ThreadPoolExecutor

        lock = threading.Lock()
        items = []
        counts = {}

        def work(n):
            for i in range(1000):
                with lock:
                    items.append(i)
                    counts[n] = counts.get(n, 0) + 1

        threads = [threading.Thread(target=work, args=(n,)) for n in range(8)]
        for thread in threads:
            thread.start()
        for thread in threads:
            thread.join()
        print(len(items), sum(items), sorted(counts.items()))
        with ThreadPoolExecutor(4) as executor:
            print(list(executor.map(lambda x: x * x, range(10))))
        print(threading.active_count(), threading.current_thread().name)
    "},
)];

fn build(dir: &Path, files: &Files, python: &str) -> PathBuf {
    for (path, source) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, source).unwrap();
    }
    let output = support::ferropy(dir)
        .args([
            "build",
            "--fallback",
            "--python-version",
            python,
            files[0].0,
        ])
        .output()
        .unwrap();
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{error}");
    assert!(
        error.contains("runs in the embedded CPython interpreter"),
        "{error}"
    );
    let stem = Path::new(files[0].0).file_stem().unwrap();
    dir.join(stem)
}

fn cpython(python: &str, dir: &Path, script: &str, args: &[&str]) -> Output {
    Command::new(format!("python{python}"))
        .current_dir(dir)
        .arg(script)
        .args(args)
        .output()
        .unwrap_or_else(|error| panic!("CPython {python} must be installed: {error}"))
}

// Compare stdout, the exit status and the final stderr line.
fn assert_same(python: &str, native: &Output, expected: &Output) {
    assert_eq!(
        String::from_utf8_lossy(&native.stdout),
        String::from_utf8_lossy(&expected.stdout),
        "{python}"
    );
    assert_eq!(native.status.code(), expected.status.code(), "{python}");
    let last = |output: &Output| {
        String::from_utf8_lossy(&output.stderr)
            .lines()
            .last()
            .unwrap_or_default()
            .to_owned()
    };
    assert_eq!(last(native), last(expected), "{python}");
}

fn matches_cpython(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, PROGRAM, python);
    let args = ["one", "two words"];
    let native = Command::new(&binary).args(args).output().unwrap();
    assert_same(python, &native, &cpython(python, &dir, PROGRAM[0].0, &args));

    let binary = build(&dir, LAYOUT, python);
    let native = Command::new(&binary).output().unwrap();
    assert_same(python, &native, &cpython(python, &dir, LAYOUT[0].0, &[]));

    let exits: &Files = &[("exits.py", "import sys\nprint('bye')\nsys.exit(3)\n")];
    let binary = build(&dir, exits, python);
    let native = Command::new(&binary).output().unwrap();
    assert_same(python, &native, &cpython(python, &dir, exits[0].0, &[]));

    let raises: &Files = &[(
        "raises.py",
        "def f(x):\n    return {}[x]\n\nprint('start')\nf('key')\n",
    )];
    let binary = build(&dir, raises, python);
    let native = Command::new(&binary).output().unwrap();
    // Before 3.13, CPython prints tracebacks in C, reading source lines only
    // from files on disk, so code in the archive shows none, as in a zip
    // application. Later releases print through the traceback module, which
    // asks the archive's loader.
    if !matches!(python, "3.11" | "3.12") {
        let traceback = String::from_utf8_lossy(&native.stderr);
        assert!(traceback.contains("    return {}[x]"), "{traceback}");
    }
    assert_same(python, &native, &cpython(python, &dir, raises[0].0, &[]));

    // LAYOUT's `queue.py` would shadow the module `concurrent.futures`
    // imports.
    let dir = dir.join("concurrency");
    fs::create_dir(&dir).unwrap();
    let binary = build(&dir, THREADS, python);
    let native = Command::new(&binary).output().unwrap();
    assert_same(python, &native, &cpython(python, &dir, THREADS[0].0, &[]));
}

#[test]
#[cfg_attr(
    all(test_python, not(test_python = "3.11")),
    ignore = "FERROPY_TEST_PYTHON names another release"
)]
fn matches_cpython_3_11() {
    matches_cpython("3.11");
}

#[test]
#[cfg_attr(
    all(test_python, not(test_python = "3.12")),
    ignore = "FERROPY_TEST_PYTHON names another release"
)]
fn matches_cpython_3_12() {
    matches_cpython("3.12");
}

#[test]
#[cfg_attr(
    all(test_python, not(test_python = "3.13")),
    ignore = "FERROPY_TEST_PYTHON names another release"
)]
fn matches_cpython_3_13() {
    matches_cpython("3.13");
}

#[test]
#[cfg_attr(
    all(test_python, not(test_python = "3.14")),
    ignore = "FERROPY_TEST_PYTHON names another release"
)]
fn matches_cpython_3_14() {
    matches_cpython("3.14");
}

#[test]
#[cfg_attr(
    all(test_python, not(test_python = "3.15")),
    ignore = "FERROPY_TEST_PYTHON names another release"
)]
fn matches_cpython_3_15() {
    matches_cpython("3.15");
}

// Files that redirect an installed Python's imports, placed beside the
// binary and one directory up, leave the program's imports alone.
#[test]
#[cfg_attr(
    all(test_python, not(test_python = "3.14")),
    ignore = "FERROPY_TEST_PYTHON names another release"
)]
fn ignores_files_beside_the_binary() {
    let dir = support::test_dir();
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let probe: &Files = &[(
        "probe.py",
        "import sys\nprint(sys.path == [sys.executable], sys.prefix == sys.executable)\n",
    )];
    let binary = build(&bin, probe, "3.14");
    let packages = dir.join("lib/python3.14/site-packages");
    fs::create_dir_all(&packages).unwrap();
    fs::write(
        packages.join("planted.pth"),
        "import sys; print('planted')\n",
    )
    .unwrap();
    for venv in [&dir, &bin] {
        fs::write(venv.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
    }
    fs::write(bin.join("probe._pth"), "/tmp\n").unwrap();
    let output = Command::new(&binary).output().unwrap();
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "True True\n",
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// A package the archive leaves out fails the build instead of the program.
#[test]
#[cfg_attr(
    all(test_python, not(test_python = "3.14")),
    ignore = "FERROPY_TEST_PYTHON names another release"
)]
fn rejects_packages_left_out() {
    let dir = support::test_dir();
    fs::write(dir.join("gui.py"), "import tkinter\n").unwrap();
    let output = support::ferropy(&dir)
        .args(["build", "--fallback", "--python-version", "3.14", "gui.py"])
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
}

// A build replaces the binary that `ferropy run` is still running.
#[test]
#[cfg_attr(
    all(test_python, not(test_python = "3.14")),
    ignore = "FERROPY_TEST_PYTHON names another release"
)]
fn rebuilds_a_running_binary() {
    let dir = support::test_dir();
    let waits: &Files = &[(
        "waits.py",
        "import sys\nprint('ready', flush=True)\nsys.stdin.read()\nprint('first')\n",
    )];
    build(&dir, waits, "3.14");
    let mut running = support::ferropy(&dir)
        .args(["run", "--fallback", "--python-version", "3.14", "waits.py"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(running.stdout.take().unwrap());
    let mut line = String::new();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line, "ready\n");

    let rebuilt: &Files = &[(
        "waits.py",
        "def untyped(x):\n    return x\n\nprint(untyped('second'))\n",
    )];
    let output = Command::new(build(&dir, rebuilt, "3.14")).output().unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "second\n");
    drop(running.stdin.take());
    line.clear();
    stdout.read_line(&mut line).unwrap();
    assert_eq!(line, "first\n");
    assert!(running.wait().unwrap().success());
}
