//! Run a built program and `CPython` on its source, and compare their exit
//! codes, stdout and stderr.
//!
//! Both run from the corpus root, which programs running at the same time
//! share, with empty standard input. The program's own path becomes
//! `<program>`, and the directories modules load from become `<library>`.

use std::{
    fs::File,
    io::{Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};

use anyhow::{Context, Result};
use process_control::{ChildExt as _, Control as _};

use super::fallback::Environment;

/// A hang guard, as in the differential test: far above any program that
/// finishes, so it needs no tuning.
const TIME_LIMIT: Duration = Duration::from_mins(1);

/// How a built program behaves compared with `CPython`.
pub(super) enum Behavior {
    Identical,
    /// `CPython` itself behaves differently when the program runs again.
    Nondeterministic,
    /// Both run for longer than the time limit.
    TimedOut,
    Mismatch(Mismatch),
}

/// The first way a built program differs from `CPython`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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

/// A finished run's exit code, stdout and stderr, normalized.
#[derive(PartialEq)]
struct Run {
    code: Option<i64>,
    stdout: String,
    stderr: String,
}

/// Compare `binary`, built from the program at `path` in `checkout`, with
/// `environment`'s Python running the program. If they differ, `CPython`
/// runs it again: a program `CPython` does not repeat cannot be compared.
///
/// The binary unpacks its program into `cache` rather than the user's
/// cache, which would keep every corpus binary's copy, 18 GB in all.
pub(super) fn compare(
    binary: &Path,
    cache: &Path,
    checkout: &Path,
    path: &str,
    environment: &Environment,
) -> Result<Behavior> {
    let paths = paths(binary, checkout, path, &environment.libraries);
    let run = |command: &mut Command| run(command, checkout, &paths);
    let cpython = || run(Command::new(&environment.python).arg(path));
    let native = run(Command::new(binary).env("FERROPY_CACHE_DIR", cache))?;
    let expected = cpython()?;
    // Two runs that time out have no output to compare.
    match (&native, &expected) {
        (None, None) => return Ok(Behavior::TimedOut),
        (Some(native), Some(expected)) if native == expected => return Ok(Behavior::Identical),
        _ => {}
    }
    if cpython()? != expected {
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

/// The paths that differ between the binary and `CPython`, each with what
/// replaces it, most specific first.
fn paths(
    binary: &Path,
    checkout: &Path,
    path: &str,
    libraries: &[PathBuf],
) -> Vec<(String, &'static str)> {
    const PROGRAM: &str = "<program>";
    const LIBRARY: &str = "<library>/";
    let binary = binary.display().to_string();
    let source = checkout.join(path);
    let dir = source.parent().unwrap_or(checkout).display().to_string();
    let name = source.file_name().unwrap_or_default().display();
    let mut paths = vec![
        // The binary runs the program as `__main__.py` in its archive, which
        // also holds it under its own name for programs that import it.
        (format!("{binary}/__main__.py"), PROGRAM),
        (format!("{binary}/{name}"), PROGRAM),
        (source.display().to_string(), PROGRAM),
        (format!("{binary}/"), LIBRARY),
        // The binary lies in the program's directory.
        (binary, PROGRAM),
    ];
    paths.extend(
        libraries
            .iter()
            .map(|library| (format!("{}/", library.display()), LIBRARY)),
    );
    paths.extend([(format!("{dir}/"), LIBRARY), (path.to_owned(), PROGRAM)]);
    paths
}

/// `bytes` as text with each of `paths` replaced in turn.
fn normalize(bytes: &[u8], paths: &[(String, &str)]) -> String {
    paths.iter().fold(
        String::from_utf8_lossy(bytes).into_owned(),
        |text, (from, to)| text.replace(from.as_str(), to),
    )
}

/// Run `command` from `checkout` with empty standard input, and normalize
/// `paths` in its output. Returns `None` past [`TIME_LIMIT`]. Output goes to
/// files, not pipes, which processes outliving the program would hold open.
fn run(command: &mut Command, checkout: &Path, paths: &[(String, &str)]) -> Result<Option<Run>> {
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
    let read = |file: &mut File| -> Result<String> {
        let mut bytes = Vec::new();
        file.seek(SeekFrom::Start(0))?;
        file.read_to_end(&mut bytes)?;
        Ok(normalize(&bytes, paths))
    };
    Ok(Some(Run {
        code: status.code(),
        stdout: read(&mut stdout)?,
        stderr: read(&mut stderr)?,
    }))
}

// The report runs on Unix only, where paths join with `/`.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn normalizes_paths_that_differ() {
        let binary = Path::new("/c/sorts/.ferropy/bubble/bubble.py");
        let paths = paths(
            binary,
            Path::new("/c"),
            "sorts/bubble.py",
            &[PathBuf::from("/py/lib")],
        );
        let cases = [
            ("/c/sorts/.ferropy/bubble/bubble.py", "<program>"),
            (
                "/c/sorts/.ferropy/bubble/bubble.py/__main__.py",
                "<program>",
            ),
            ("/c/sorts/.ferropy/bubble/bubble.py/bubble.py", "<program>"),
            ("/c/sorts/bubble.py", "<program>"),
            ("sorts/bubble.py", "<program>"),
            (
                "/c/sorts/.ferropy/bubble/bubble.py/json/decoder.py",
                "<library>/json/decoder.py",
            ),
            ("/py/lib/json/decoder.py", "<library>/json/decoder.py"),
            ("/c/sorts/helper.py", "<library>/helper.py"),
        ];
        for (text, expected) in cases {
            assert_eq!(normalize(text.as_bytes(), &paths), expected, "{text}");
        }
    }
}
