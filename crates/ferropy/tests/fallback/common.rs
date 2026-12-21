use std::{
    env,
    fmt::Write as _,
    fs, mem,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::Duration,
};

use indoc::{formatdoc, indoc};

use crate::support::{self, Program};

// Settings that CPython passes on to workers as interpreter flags: `-OO`,
// `-P`, `-W` and `-X dev`.
pub(super) const FLAGS: &[(&str, &str)] = &[
    ("PYTHONOPTIMIZE", "2"),
    ("PYTHONSAFEPATH", "1"),
    ("PYTHONWARNINGS", "ignore::DeprecationWarning"),
    ("PYTHONDEVMODE", "1"),
];

pub(super) fn other_release(python: &str) -> &'static str {
    support::RELEASES
        .into_iter()
        .rev()
        .find(|release| *release != python.trim_end_matches('t'))
        .expect("this check needs two supported Python releases")
}

pub(super) fn venv(dir: &Path, python: &str) -> PathBuf {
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

pub(super) fn suffix(python: &str) -> String {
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

pub(super) fn copy(from: &Path, to: &Path) {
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
pub(super) fn native(binary: &Path) -> Command {
    let mut command = Command::new(binary);
    command.env("FERROPY_CACHE_DIR", support::cache());
    command
}

// Each directory the binaries run with `cache` unpacked, with the paths of
// the files in it relative to it.
pub(super) fn unpacked(cache: &Path) -> Vec<(PathBuf, Vec<String>)> {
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

pub(super) fn build(dir: &Path, program: impl Into<Program>, python: &str) -> PathBuf {
    try_build(dir, program, python, &[]).unwrap_or_else(|error| panic!("{error}"))
}

// Isolate builds from the test runner's Python environment. Use source-only
// fallback here; the mixed tests cover per-program interpreter links.
pub(super) fn try_build(
    dir: &Path,
    program: impl Into<Program>,
    python: &str,
    args: &[&str],
) -> Result<PathBuf, String> {
    let (binary, warning) = try_build_with(dir, program, python, &["--backend", "source"], args)?;
    assert!(all_from_source(&warning), "{warning}");
    Ok(binary)
}

pub(super) fn all_from_source(warning: &str) -> bool {
    warning
        .split_once("so all ")
        .and_then(|(_, rest)| {
            rest.split_once(" units run from source in the embedded CPython interpreter")
        })
        .and_then(|(counts, _)| counts.split_once(" of its "))
        .is_some_and(|(source, total)| source == total)
}

// Assert the source-unit count on 3.12+; 3.11 runs entirely from source.
pub(super) fn build_natively(
    dir: &Path,
    program: impl Into<Program>,
    python: &str,
    units: &str,
) -> PathBuf {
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

pub(super) fn try_build_with(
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

pub(super) fn cpython(python: &str, dir: &Path, script: &str, args: &[&str]) -> Output {
    run(support::cpython(python)
        .current_dir(dir)
        .arg(script)
        .args(args))
}

// Run `command` to completion. A process pool that deadlocks is killed and
// fails with its stderr so far instead of hanging the test run.
pub(super) fn run(command: &mut Command) -> Output {
    // Far above the seconds a run takes, so only a hang reaches it.
    const DEADLINE: Duration = Duration::from_mins(2);
    support::run_within(command, DEADLINE)
        .unwrap_or_else(|stderr| panic!("{command:?} ran past {DEADLINE:?}:\n{stderr}"))
}

pub(super) fn last_line(output: &mut Output) -> String {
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

pub(super) fn assert_same(python: &str, native: &Output, expected: &Output) {
    assert_eq!(
        support::Outcome::of(native),
        support::Outcome::of(expected),
        "{python}: {}",
        String::from_utf8_lossy(&native.stderr)
    );
}

pub(super) const HELLO: &str = indoc! {"
    def untyped(x):
        return x

    print(untyped('hello'))
"};

// A virtual environment for `installed` in `dir/name`, its site-packages,
// and a build there of `program` for `python` that must fail, returning its
// error. Callers check the error for a fragment instead of pinning it,
// because it names the release and the temporary environment.
pub(super) fn rejected<'a>(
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

// The start methods each platform supports, its default first: forkserver
// on Linux since 3.14, spawn elsewhere. CPython defaults to spawn on macOS
// because fork is unsafe with the system frameworks, so fork stays out there.
pub(super) const START_METHODS: &[&str] = if cfg!(target_os = "linux") {
    &["forkserver", "spawn", "fork"]
} else if cfg!(target_os = "macos") {
    &["spawn", "forkserver"]
} else {
    &["spawn"]
};
