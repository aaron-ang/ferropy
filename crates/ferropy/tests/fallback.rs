// Programs the strict gate rejects run in the embedded interpreter and must
// behave as CPython runs them, on every supported release.

mod support;

use std::{
    env,
    ffi::OsString,
    fs,
    io::{ErrorKind, Read},
    mem,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use indoc::indoc;

// A program's modules by path, entry file first.
type Files<'a> = [(&'a str, &'a str)];

// Untyped code, the standard library, C extension modules and a module of
// the program's own. JSON keeps the arguments ASCII on every console.
const PROGRAM: &Files = &[
    (
        "program.py",
        indoc! {r#"
            import collections, decimal, hashlib, json, sqlite3, ssl, sys
            from helper import double

            def untyped(x):
                return x * 2

            counts = collections.Counter("abracadabra")
            print(json.dumps({"a": [1, 2]}), untyped(21), double(4))
            print(counts.most_common(2), decimal.Decimal("1.1") * 3)
            print(hashlib.sha256(b"x").hexdigest()[:12])
            print(sqlite3.connect(":memory:").execute("select 1 + 1").fetchone())
            print(ssl.PROTOCOL_TLS_CLIENT.name)
            print(__name__)
            print(json.dumps(sys.argv))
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

// A module that shadows the standard library, a namespace package, a
// module that imports the entry file by name, and a module imported only in
// a class body.
const LAYOUT: &Files = &[
    (
        "layout.py",
        indoc! {r#"
            import queue
            from utils import helpers
            import shared

            def untyped(x):
                return x

            class Config:
                import settings

            VALUE = "entry"
            if __name__ == "__main__":
                print(queue.NAME, untyped(helpers.VALUE), shared.entry())
                print(Config.settings.NAME)
        "#},
    ),
    ("settings.py", "NAME = 'settings'\n"),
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

// Process pools and a process under the start method the first argument
// names. Each worker reports the name its main module runs under, which
// differs between fork and the methods that start the binary again, and
// whether it imported site. The last line shows that the program and its
// workers leave out user site-packages.
const PROCESSES: &Files = &[(
    "processes.py",
    indoc! {r#"
        import multiprocessing, os, sys
        from concurrent.futures import ProcessPoolExecutor

        def square(x):
            environ = "FERROPY_WORKER" in os.environ
            site = "site" in sys.modules, sys.flags.no_site
            return x * x, __name__, sys.argv[1:], environ, site

        def no_user_site():
            return sys.flags.no_user_site

        if __name__ == "__main__":
            method = sys.argv[1]
            context = multiprocessing.get_context(method)
            with context.Pool(2) as pool:
                print(pool.map(square, range(4)), flush=True)
            with ProcessPoolExecutor(2, mp_context=context) as executor:
                print(list(executor.map(square, range(4))), flush=True)
            process = context.Process(target=sys.exit, args=(3,))
            process.start()
            process.join()
            print(process.exitcode, "FERROPY_WORKER" in os.environ)
            with context.Pool(1) as pool:
                print("no_user_site", sys.flags.no_user_site, pool.apply(no_user_site))
    "#},
)];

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
    let stem = Path::new(files[0].0).file_stem().unwrap().to_str().unwrap();
    dir.join(format!("{stem}{}", env::consts::EXE_SUFFIX))
}

// CI names the interpreter for `FERROPY_TEST_PYTHON`'s release, since
// setup-python installs no `pythonX.Y` command on Windows.
fn interpreter(python: &str) -> OsString {
    match env::var_os("FERROPY_TEST_CPYTHON") {
        Some(path) if env::var("FERROPY_TEST_PYTHON").is_ok_and(|test| test == python) => path,
        _ => format!("python{python}").into(),
    }
}

fn cpython(python: &str, dir: &Path, script: &str, args: &[&str]) -> Output {
    run(Command::new(interpreter(python))
        .current_dir(dir)
        .arg(script)
        .args(args))
}

// Run `command` to completion. A process pool that deadlocks is killed and
// fails with its stderr so far instead of hanging the test run.
fn run(command: &mut Command) -> Output {
    // Far above the seconds a run takes, so only a hang reaches it.
    const DEADLINE: Duration = Duration::from_mins(2);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("cannot run {command:?}: {error}"));
    let stdout = drain(child.stdout.take().unwrap());
    let stderr = drain(child.stderr.take().unwrap());
    let start = Instant::now();
    let expired = |child: &mut Child| {
        if start.elapsed() > DEADLINE {
            child.kill().ok();
            child.wait().ok();
            panic!(
                "{command:?} ran past {DEADLINE:?}:\n{}",
                String::from_utf8_lossy(&stderr.0.lock().unwrap())
            );
        }
        thread::sleep(Duration::from_millis(10));
    };
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        expired(&mut child);
    };
    // Workers that outlive the process keep its pipes open.
    while !(stdout.1.is_finished() && stderr.1.is_finished()) {
        expired(&mut child);
    }
    let take =
        |pipe: (Arc<Mutex<Vec<u8>>>, JoinHandle<()>)| mem::take(&mut *pipe.0.lock().unwrap());
    Output {
        status,
        stdout: take(stdout),
        stderr: take(stderr),
    }
}

fn drain(mut pipe: impl Read + Send + 'static) -> (Arc<Mutex<Vec<u8>>>, JoinHandle<()>) {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let shared = Arc::clone(&bytes);
    // Each chunk is stored as it arrives, so a run past the deadline still
    // shows its stderr.
    let reader = thread::spawn(move || {
        let mut chunk = [0; 4096];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => shared.lock().unwrap().extend_from_slice(&chunk[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => panic!("cannot read the output: {error}"),
            }
        }
    });
    (bytes, reader)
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

// One test of each check per release, `<check>::python_3_XX`, which runs
// only where FERROPY_TEST_PYTHON names that release or nothing.
macro_rules! per_release {
    ($($check:ident),* $(,)?) => {
        per_release!([
            "3.11" python_3_11,
            "3.12" python_3_12,
            "3.13" python_3_13,
            "3.14" python_3_14,
            "3.15" python_3_15,
        ]: $($check),*);
    };
    ($releases:tt: $($check:ident),* $(,)?) => {$(
        per_release!(@check $check $releases);
    )*};
    (@check $check:ident [$($python:literal $name:ident),* $(,)?]) => {
        mod $check {$(
            #[test]
            #[cfg_attr(
                all(test_python, not(test_python = $python)),
                ignore = "FERROPY_TEST_PYTHON names another release"
            )]
            fn $name() {
                super::$check($python);
            }
        )*}
    };
}

per_release!(
    runs_like_cpython,
    imports_like_cpython,
    exits_like_cpython,
    raises_like_cpython,
    threads_like_cpython,
    processes_like_cpython,
    runs_only_its_own_workers,
    runs_worker_commands_like_python_c,
    runs_from_another_directory,
);
per_release!(["3.14" python_3_14]: ignores_files_beside_the_binary, rejects_packages_left_out);
#[cfg(unix)]
per_release!(["3.14" python_3_14]: rebuilds_a_running_binary);

fn runs_like_cpython(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, PROGRAM, python);
    let args = ["one", "two words", "é", "😀"];
    let mut native = run(Command::new(&binary).args(args));
    let mut expected = cpython(python, &dir, PROGRAM[0].0, &args);
    let decode =
        |output: &mut Output| -> Vec<String> { serde_json::from_str(&last_line(output)).unwrap() };
    // `sys.argv[0]` is the program as invoked, as with a zip application.
    let mut invoked = decode(&mut expected);
    binary.to_str().unwrap().clone_into(&mut invoked[0]);
    assert_eq!(decode(&mut native), invoked, "{python}");
    assert_same(python, &native, &expected);
}

fn imports_like_cpython(python: &str) {
    let dir = support::test_dir();
    let native = run(&mut Command::new(build(&dir, LAYOUT, python)));
    assert_same(python, &native, &cpython(python, &dir, LAYOUT[0].0, &[]));
}

fn exits_like_cpython(python: &str) {
    let dir = support::test_dir();
    let exits: &Files = &[("exits.py", "import sys\nprint('bye')\nsys.exit(3)\n")];
    let native = run(&mut Command::new(build(&dir, exits, python)));
    assert_same(python, &native, &cpython(python, &dir, exits[0].0, &[]));
}

fn raises_like_cpython(python: &str) {
    let dir = support::test_dir();
    let raises: &Files = &[(
        "raises.py",
        "def f(x):\n    return {}[x]\n\nprint('start')\nf('key')\n",
    )];
    let native = run(&mut Command::new(build(&dir, raises, python)));
    // Before 3.13, CPython prints tracebacks in C, reading source lines only
    // from files on disk, so code in the archive shows none, as in a zip
    // application. Later releases print through the traceback module, which
    // asks the archive's loader.
    if !matches!(python, "3.11" | "3.12") {
        let traceback = String::from_utf8_lossy(&native.stderr);
        assert!(traceback.contains("    return {}[x]"), "{traceback}");
    }
    assert_same(python, &native, &cpython(python, &dir, raises[0].0, &[]));
}

fn threads_like_cpython(python: &str) {
    let dir = support::test_dir();
    let native = run(&mut Command::new(build(&dir, THREADS, python)));
    assert_same(python, &native, &cpython(python, &dir, THREADS[0].0, &[]));
}

fn processes_like_cpython(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, PROCESSES, python);
    for env in [&[], FLAGS] {
        for method in START_METHODS {
            let mut native = run(Command::new(&binary).arg(method).envs(env.iter().copied()));
            let mut expected = run(Command::new(interpreter(python))
                .current_dir(&dir)
                .args([PROCESSES[0].0, method])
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

// A worker's command line reaches the program as its arguments unless this
// binary set the token, and only `multiprocessing`'s commands run as `-c`.
fn runs_only_its_own_workers(python: &str) {
    let dir = support::test_dir();
    let echo: &Files = &[(
        "echo.py",
        "import sys\nprint(sys.argv[1:], 'site' in sys.modules, sys.flags.no_site)\n",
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
        let mut native = Command::new(&binary);
        native.args(args).env_remove("FERROPY_WORKER");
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
    let program: &Files = &[(
        "program.py",
        "def untyped(x):\n    return x\n\nprint(untyped('program'))\n",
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
    let mut native = run(Command::new(&binary)
        .current_dir(&dir)
        .arg("-s")
        .args(args)
        .env("FERROPY_WORKER", &binary));
    let mut expected = run(Command::new(interpreter(python))
        .current_dir(&dir)
        .args(args));
    assert_eq!(last_line(&mut native), "no_user_site 1", "{python}");
    assert_eq!(last_line(&mut expected), "no_user_site 0", "{python}");
    assert!(String::from_utf8_lossy(&native.stdout).starts_with("'' "));
    assert_same(&format!("{python} worker"), &native, &expected);
}

// Files that redirect an installed Python's imports, placed beside the
// binary and one directory up, leave the program's imports alone. On
// Windows, extension modules load from a second directory.
fn ignores_files_beside_the_binary(python: &str) {
    let dir = support::test_dir();
    let bin = dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let probe: &Files = &[(
        "probe.py",
        "import sys\nprint(sys.path[0] == sys.executable, sys.prefix == sys.executable, len(sys.path))\n",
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
    for venv in [&dir, &bin] {
        fs::write(venv.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap();
    }
    let pth = format!("python{}._pth", python.replace('.', ""));
    for pth in ["probe._pth", pth.as_str()] {
        fs::write(bin.join(pth), "/tmp\n").unwrap();
    }
    let output = Command::new(&binary).output().unwrap();
    let paths = if cfg!(windows) { 2 } else { 1 };
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        format!("True True {paths}\n"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

// A package the archive leaves out fails the build instead of the program.
fn rejects_packages_left_out(python: &str) {
    let dir = support::test_dir();
    fs::write(dir.join("gui.py"), "import tkinter\n").unwrap();
    let output = support::ferropy(&dir)
        .args(["build", "--fallback", "--python-version", python, "gui.py"])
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

// A build replaces the binary that `ferropy run` is still running. Windows
// cannot replace a running executable.
#[cfg(unix)]
fn rebuilds_a_running_binary(python: &str) {
    use std::{
        io::{BufRead as _, BufReader},
        process::Stdio,
    };

    let dir = support::test_dir();
    let waits: &Files = &[(
        "waits.py",
        "import sys\nprint('ready', flush=True)\nsys.stdin.read()\nprint('first')\n",
    )];
    build(&dir, waits, python);
    let mut running = support::ferropy(&dir)
        .args(["run", "--fallback", "--python-version", python, "waits.py"])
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
    let output = Command::new(build(&dir, rebuilt, python)).output().unwrap();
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
            .args(["build", "--fallback", "--python-version", python, "-o"])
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
    let binary = format!("moved{}", env::consts::EXE_SUFFIX);
    // Static builds ship one file. Windows adds libpython, the C runtime and
    // the extension modules' directory.
    let mut names: Vec<String> = fs::read_dir(&out)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| *name != binary)
        .collect();
    names.sort();
    if cfg!(windows) {
        let libpython = format!("python{}", python.replace('.', ""));
        let runtime = names.split_off(2);
        assert_eq!(names, [libpython.clone(), format!("{libpython}.dll")]);
        assert!(
            !runtime.is_empty() && runtime.iter().all(|name| name.starts_with("vcruntime")),
            "{runtime:?}"
        );
    } else {
        assert!(names.is_empty(), "{names:?}");
    }
    let binary = out.join(binary);
    let elsewhere = support::tempdir();
    let native = run(Command::new(&binary).current_dir(elsewhere.path()));
    assert_same(python, &native, &cpython(python, &dir, "moved.py", &[]));
}
