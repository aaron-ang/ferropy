// Compare every vendored corpus program with CPython on each supported
// release. `cargo xtask corpus --sync` vendors the programs the strict gate
// accepts into `tests/corpus/programs`.
//
// Each program runs with empty standard input and must not hang under
// CPython or ferropy. A program that reads input or runs for longer than
// `TIME_LIMIT` is listed under `[skip]` in `tests/corpus/corpus.toml`, with
// the reason, and is not vendored.

use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use super::{PYTHONS, support};

// How long a program may run, under CPython or natively, once compiled. The
// limit is a hang guard, not a performance threshold: it only stops a
// program that would never finish, so it sits far above any program that
// belongs in a test run, even on a loaded CI runner, and needs no tuning.
const TIME_LIMIT: Duration = Duration::from_secs(60);

#[test]
fn corpus_programs_match_cpython() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/corpus/programs");
    // Package markers come along with the programs beside them.
    let programs: Vec<_> = programs(&root)
        .into_iter()
        .filter(|program| {
            program
                .file_name()
                .is_some_and(|name| name != "__init__.py")
        })
        .collect();
    let next = AtomicUsize::new(0);
    let failures = Mutex::new(Vec::new());
    let workers = thread::available_parallelism().map_or(1, usize::from);
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                while let Some(program) = programs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let found = compare(&root, program);
                    failures.lock().unwrap().extend(found);
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

// The vendored programs under `root`, by path from it.
fn programs(root: &Path) -> Vec<PathBuf> {
    fn walk(root: &Path, dir: &Path, programs: &mut Vec<PathBuf>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, programs);
            } else if path.extension().is_some_and(|ext| ext == "py") {
                programs.push(path.strip_prefix(root).unwrap().to_owned());
            }
        }
    }
    let mut programs = Vec::new();
    if root.exists() {
        walk(root, root, &mut programs);
    }
    programs.sort();
    programs
}

// Run `program` under ferropy and CPython on every release and describe
// each difference. The vendored modules in its directory and below come
// along, so that its imports resolve.
fn compare(root: &Path, program: &Path) -> Vec<String> {
    let package = root.join(program.parent().unwrap());
    let name = program.file_name().unwrap().to_str().unwrap();
    let stem = program.file_stem().unwrap().to_str().unwrap();
    let mut modules: Vec<_> = programs(&package)
        .into_iter()
        .map(|module| module.to_str().unwrap().replace('\\', "/"))
        .collect();
    // The entry module comes first.
    modules.sort_by_key(|module| module != name);
    let sources: Vec<_> = modules
        .iter()
        .map(|module| fs::read_to_string(package.join(module)).unwrap())
        .collect();
    let files: Vec<(&str, &str)> = modules
        .iter()
        .map(String::as_str)
        .zip(sources.iter().map(String::as_str))
        .collect();

    let dir = support::tempdir();
    let dir = dir.path();
    let mut failures = Vec::new();
    for version in PYTHONS {
        let label = format!("{} on {version}", program.display());
        let checked = super::check(dir, &files, version);
        if !checked.status.success() {
            let error = String::from_utf8_lossy(&checked.stderr);
            failures.push(format!("{label}: ferropy rejects it\n{error}"));
            continue;
        }
        let rust = fs::read_to_string(dir.join(".ferropy").join(stem).join("src/main.rs")).unwrap();
        // Compile before starting the clock, which only times the runs.
        let binary = super::compile(&rust);
        let python = run(super::cpython_command(version, &dir.join(name)).current_dir(dir));
        let native = run(Command::new(binary).current_dir(dir));
        let slow = match (&python, &native) {
            (None, _) => Some("CPython"),
            (_, None) => Some("ferropy"),
            _ => None,
        };
        if let Some(slow) = slow {
            // Later releases would only time out again.
            failures.push(format!(
                "{label}: ran for more than {TIME_LIMIT:?} under {slow}; list it under \
                 [skip] in tests/corpus/corpus.toml"
            ));
            break;
        }
        if let Some(difference) = difference(&python.unwrap(), &native.unwrap()) {
            failures.push(format!("{label}: {difference}"));
        }
    }
    failures
}

// Describe how the native program's output differs from CPython's. A native
// program reports an uncaught exception as CPython's traceback does from the
// exception header on, without the stack: whole lines that end CPython's
// stderr, which covers multi-line messages, notes and exception groups.
fn difference(python: &Output, native: &Output) -> Option<String> {
    let text = |bytes: &[u8]| String::from_utf8_lossy(bytes).into_owned();
    let (expected, actual) = (text(&python.stderr), text(&native.stderr));
    let stderr_matches = if expected.starts_with("Traceback (most recent call last):") {
        let report = actual.trim_end();
        !report.is_empty()
            && expected
                .trim_end()
                .strip_suffix(report)
                .is_some_and(|stack| stack.ends_with('\n'))
    } else {
        expected == actual
    };
    let mismatch = |stream: &str, expected: &str, actual: &str| {
        format!("{stream} differs\n--- CPython\n{expected}\n--- ferropy\n{actual}")
    };
    if python.status.code() != native.status.code() {
        Some(format!(
            "exit status differs: CPython {:?}, ferropy {:?}\n--- CPython stderr\n{expected}\n\
             --- ferropy stderr\n{actual}",
            python.status.code(),
            native.status.code()
        ))
    } else if python.stdout != native.stdout {
        Some(mismatch(
            "stdout",
            &text(&python.stdout),
            &text(&native.stdout),
        ))
    } else if !stderr_matches {
        Some(mismatch("stderr", &expected, &actual))
    } else {
        None
    }
}

// Run `command` with empty standard input, or return `None` if it runs for
// longer than `TIME_LIMIT`.
fn run(command: &mut Command) -> Option<Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("cannot run {command:?}: {error}"));
    // Drain both pipes while the program runs, so it never blocks on a
    // full one.
    let drain = |pipe: Option<Box<dyn Read + Send>>| {
        let mut pipe = pipe.unwrap();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            pipe.read_to_end(&mut bytes).unwrap();
            bytes
        })
    };
    let stdout = drain(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let stderr = drain(child.stderr.take().map(|pipe| Box::new(pipe) as _));
    let deadline = Instant::now() + TIME_LIMIT;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if Instant::now() >= deadline {
            child.kill().ok();
            child.wait().ok();
            return None;
        }
        thread::sleep(Duration::from_millis(5));
    };
    Some(Output {
        status,
        stdout: stdout.join().unwrap(),
        stderr: stderr.join().unwrap(),
    })
}
