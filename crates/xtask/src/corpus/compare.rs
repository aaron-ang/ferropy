//! Compare built programs with `CPython` by exit status, stdout, and stderr.
//! Runs share the corpus root and use empty stdin. Normalize program paths to
//! `<program>` and imported module directories to `<library>`.

use std::{
    fs::{self, File},
    io::{self, Read as _, Seek as _, SeekFrom},
    panic,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use anyhow::{Context, Result};
use process_control::{ChildExt as _, Control as _};
use serde::{Deserialize, Serialize};

use super::fallback::Environment;

/// A hang guard, as in the differential test: far above any program that
/// finishes, so it needs no tuning.
const TIME_LIMIT: Duration = Duration::from_mins(1);

/// How a built program behaves compared with `CPython`.
#[derive(Deserialize, Serialize)]
pub(super) enum Behavior {
    Identical,
    /// `CPython` itself behaves differently when the program runs again, or
    /// the manifest lists the output as varying.
    Nondeterministic,
    /// Both run for longer than the time limit.
    TimedOut,
    Mismatch(Mismatch),
}

/// The first way a built program differs from `CPython`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
pub(super) enum Mismatch {
    BinaryTimedOut,
    CPythonTimedOut,
    ExitCode,
    Stdout,
    Stderr,
}

impl Mismatch {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::BinaryTimedOut => "only the binary times out",
            Self::CPythonTimedOut => "only CPython times out",
            Self::ExitCode => "exit code",
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
        }
    }
}

#[derive(PartialEq)]
struct Run {
    code: Option<i64>,
    stdout: String,
    stderr: String,
}

struct Output {
    code: Option<i64>,
    stdout: Vec<u8>,
    stderr: Vec<u8>,
}

impl Output {
    fn normalize(&self, paths: &[(String, &str)]) -> Run {
        Run {
            code: self.code,
            stdout: normalize(&self.stdout, paths),
            stderr: normalize(&self.stderr, paths),
        }
    }
}

/// Compare `binary`, built from the program at `path` in `checkout`, with
/// `environment`'s Python running the program.
///
/// The two runs are independent, so they first run at the same time, and a
/// program that runs past the time limit costs one limit rather than two.
/// Runs that agree, or both time out, settle the comparison. Two runs that
/// time out together might finish alone, with less contention, but running
/// them again would cost the two limits this saves. Other runs may have got
/// in each other's way, as two servers on one port do, so they run again
/// one at a time. If they still differ, `CPython` runs once more: a program
/// `CPython` does not repeat cannot be compared. As one more run can repeat
/// varying output by chance, the manifest lists such programs, and only the
/// exit code of one that `varies` is compared.
///
/// The binary unpacks its program into `cache` rather than the user's
/// cache, which would keep every corpus binary's copy, 18 GB in all. The
/// program is for the Python release `python`.
pub(super) fn compare(
    binary: &Path,
    cache: &Path,
    checkout: &Path,
    path: &str,
    python: &str,
    environment: &Environment,
    varies: bool,
) -> Result<Behavior> {
    let native = || {
        run(
            Command::new(binary).env("FERROPY_CACHE_DIR", cache),
            checkout,
        )
    };
    let cpython = || run(Command::new(&environment.python).arg(path), checkout);
    let (together, expected) = thread::scope(|scope| {
        let together = scope.spawn(native);
        let expected = cpython();
        let together = together
            .join()
            .unwrap_or_else(|payload| panic::resume_unwind(payload));
        (together, expected)
    });
    let paths = paths(
        binary,
        unpacked(&cache.join("run"))?.as_deref(),
        unpacked(&cache.join("stdlib"))?.as_deref(),
        python,
        checkout,
        path,
        &environment.libraries,
    );
    let normalize = |output: Option<Output>| output.map(|output| output.normalize(&paths));
    if let Some(behavior) = settled(normalize(together?).as_ref(), normalize(expected?).as_ref()) {
        return Ok(behavior);
    }
    let native = normalize(native()?);
    let expected = normalize(cpython()?);
    if let Some(behavior) = settled(native.as_ref(), expected.as_ref()) {
        return Ok(behavior);
    }
    judge(native.as_ref(), expected.as_ref(), varies, || {
        Ok(normalize(cpython()?))
    })
}

/// How the binary behaves if its run differs from `CPython`'s, with `again`
/// for one more run of `CPython`.
fn judge(
    native: Option<&Run>,
    expected: Option<&Run>,
    varies: bool,
    again: impl FnOnce() -> Result<Option<Run>>,
) -> Result<Behavior> {
    // A run that times out has no exit code.
    let exit = |run: Option<&Run>| run.map(|run| run.code);
    let repeats = if varies {
        exit(native) != exit(expected) && exit(again()?.as_ref()) == exit(expected)
    } else {
        again()?.as_ref() == expected
    };
    if !repeats {
        return Ok(Behavior::Nondeterministic);
    }
    Ok(Behavior::Mismatch(match (native, expected) {
        (None, _) => Mismatch::BinaryTimedOut,
        (_, None) => Mismatch::CPythonTimedOut,
        (Some(native), Some(expected)) if native.code != expected.code => Mismatch::ExitCode,
        (Some(native), Some(expected)) if native.stdout != expected.stdout => Mismatch::Stdout,
        _ => Mismatch::Stderr,
    }))
}

/// How the binary behaves if its run and `CPython`'s agree, or both time
/// out, which leaves no output to compare.
fn settled(native: Option<&Run>, expected: Option<&Run>) -> Option<Behavior> {
    match (native, expected) {
        (None, None) => Some(Behavior::TimedOut),
        (Some(native), Some(expected)) if native == expected => Some(Behavior::Identical),
        _ => None,
    }
}

/// Find the archive extracted under `run` or `stdlib` in this binary's
/// private cache. Ignore lock files and temporary directories.
fn unpacked(dir: &Path) -> Result<Option<PathBuf>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("cannot read {}", dir.display())),
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// The paths that differ between the binary and `CPython`, each with
/// what replaces it, most specific first.
fn paths(
    binary: &Path,
    unpacked: Option<&Path>,
    home: Option<&Path>,
    python: &str,
    checkout: &Path,
    path: &str,
    libraries: &[PathBuf],
) -> Vec<(String, &'static str)> {
    const PROGRAM: &str = "<program>";
    const LIBRARY: &str = "<library>/";
    let source = checkout.join(path);
    let dir = source.parent().unwrap_or(checkout).display().to_string();
    let name = source.file_name().unwrap_or_default().display();
    let mut paths = Vec::new();
    if let Some(unpacked) = unpacked {
        let program = unpacked.join("program").display().to_string();
        paths.extend([
            // The binary runs the program as `__main__.py` in the archive's
            // `program` directory, which also holds it under its own name
            // for programs that import it, beside its other modules.
            (format!("{program}/__main__.py"), PROGRAM),
            (format!("{program}/{name}"), PROGRAM),
            (format!("{program}/"), LIBRARY),
        ]);
        // Each entry of `sys.path` with bundled packages has a directory.
        let sites = unpacked.join("site");
        paths.extend(
            (0..=libraries.len()).map(|number| (format!("{}/{number}/", sites.display()), LIBRARY)),
        );
    }
    if let Some(home) = home {
        let stdlib = home.join("lib").join(format!("python{python}"));
        paths.push((format!("{}/", stdlib.display()), LIBRARY));
    }
    paths.extend([
        (source.display().to_string(), PROGRAM),
        // The binary lies in the program's directory.
        (binary.display().to_string(), PROGRAM),
    ]);
    paths.extend(
        libraries
            .iter()
            .map(|library| (format!("{}/", library.display()), LIBRARY)),
    );
    paths.extend([(format!("{dir}/"), LIBRARY), (path.to_owned(), PROGRAM)]);
    paths
}

fn normalize(bytes: &[u8], paths: &[(String, &str)]) -> String {
    paths.iter().fold(
        String::from_utf8_lossy(bytes).into_owned(),
        |text, (from, to)| text.replace(from.as_str(), to),
    )
}

/// Run `command` from `checkout` with empty standard input. Returns `None`
/// past [`TIME_LIMIT`]. Output goes to files, not pipes, which processes
/// outliving the program would hold open.
fn run(command: &mut Command, checkout: &Path) -> Result<Option<Output>> {
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let status = command
        .current_dir(checkout)
        // Plots render to nothing rather than open a window.
        .env("MPLBACKEND", "Agg")
        .stdin(Stdio::null())
        .stdout(stdout.try_clone()?)
        .stderr(stderr.try_clone()?)
        .spawn()
        .with_context(|| format!("cannot run {command:?}"))?
        .controlled()
        .time_limit(TIME_LIMIT)
        .terminate_for_timeout()
        .wait()
        .with_context(|| format!("cannot run {command:?}"))?;
    let Some(status) = status else {
        return Ok(None);
    };
    let read = |file: &mut File| -> Result<Vec<u8>> {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(0))?;
        file.read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    Ok(Some(Output {
        code: status.code(),
        stdout: read(&mut stdout)?,
        stderr: read(&mut stderr)?,
    }))
}

// The report runs on Unix only, where paths join with `/`.

#[cfg(all(test, unix))]
mod tests;
