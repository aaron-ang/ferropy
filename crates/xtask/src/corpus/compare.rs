//! Run a built program and `CPython` on its source, and compare their exit
//! codes, stdout and stderr.
//!
//! Both run from the corpus root, which programs running at the same time
//! share, with empty standard input. The program's own path becomes
//! `<program>`, and the directories modules load from become `<library>`.

use std::{
    fs::{self, File},
    io::{self, Read as _, Seek as _, SeekFrom},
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

/// A finished run's exit code, stdout and stderr, as it wrote them.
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
/// `environment`'s Python running the program. If they differ, `CPython`
/// runs it again: a program `CPython` does not repeat cannot be compared.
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
) -> Result<Behavior> {
    let native = run(
        Command::new(binary).env("FERROPY_CACHE_DIR", cache),
        checkout,
    )?;
    let paths = paths(
        binary,
        unpacked(cache)?.as_deref(),
        python,
        checkout,
        path,
        &environment.libraries,
    );
    let native = native.map(|output| output.normalize(&paths));
    let cpython = || -> Result<Option<Run>> {
        let output = run(Command::new(&environment.python).arg(path), checkout)?;
        Ok(output.map(|output| output.normalize(&paths)))
    };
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

/// The directory under `cache` that the binary unpacked its archive into,
/// `run/<hash>`, if it got that far. The archive's lock beside it is a
/// file, and an unfinished unpacking a hidden temporary directory.
fn unpacked(cache: &Path) -> Result<Option<PathBuf>> {
    let run = cache.join("run");
    let entries = match fs::read_dir(&run) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("cannot read {}", run.display())),
    };
    for entry in entries {
        let entry = entry?;
        if entry.file_type()?.is_dir() && !entry.file_name().to_string_lossy().starts_with('.') {
            return Ok(Some(entry.path()));
        }
    }
    Ok(None)
}

/// The paths that differ between the binary, which unpacked its archive
/// into `unpacked`, and `CPython`, each with what replaces it, most specific
/// first.
fn paths(
    binary: &Path,
    unpacked: Option<&Path>,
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
        let stdlib = unpacked.join("lib").join(format!("python{python}"));
        paths.extend([
            // The binary runs the program as `__main__.py` in the archive's
            // `program` directory, which also holds it under its own name
            // for programs that import it, beside the modules it bundles.
            (format!("{program}/__main__.py"), PROGRAM),
            (format!("{program}/{name}"), PROGRAM),
            (format!("{program}/"), LIBRARY),
            (format!("{}/", stdlib.display()), LIBRARY),
        ]);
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

/// `bytes` as text with each of `paths` replaced in turn.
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
mod tests {
    use super::*;

    #[test]
    fn normalizes_paths_that_differ() {
        let binary = Path::new("/c/sorts/.ferropy/bubble/bubble.py");
        let unpacked = Path::new("/c/sorts/.ferropy/bubble/cache/run/ab12");
        let paths = paths(
            binary,
            Some(unpacked),
            "3.14",
            Path::new("/c"),
            "sorts/bubble.py",
            &[PathBuf::from("/py/lib")],
        );
        let run = "/c/sorts/.ferropy/bubble/cache/run/ab12";
        let cases = [
            (binary.to_str().unwrap().to_owned(), "<program>"),
            (format!("{run}/program/__main__.py"), "<program>"),
            (format!("{run}/program/bubble.py"), "<program>"),
            ("/c/sorts/bubble.py".to_owned(), "<program>"),
            ("sorts/bubble.py".to_owned(), "<program>"),
            (format!("{run}/program/helper.py"), "<library>/helper.py"),
            ("/c/sorts/helper.py".to_owned(), "<library>/helper.py"),
            (
                format!("{run}/program/requests/api.py"),
                "<library>/requests/api.py",
            ),
            (
                format!("{run}/lib/python3.14/json/decoder.py"),
                "<library>/json/decoder.py",
            ),
            (
                "/py/lib/json/decoder.py".to_owned(),
                "<library>/json/decoder.py",
            ),
        ];
        for (text, expected) in cases {
            assert_eq!(normalize(text.as_bytes(), &paths), expected, "{text}");
        }
    }

    #[test]
    fn finds_the_unpacked_archive() {
        let cache = tempfile::tempdir().unwrap();
        assert_eq!(unpacked(cache.path()).unwrap(), None);
        let run = cache.path().join("run");
        fs::create_dir_all(run.join(".tmpab12")).unwrap();
        fs::write(run.join("ab12.lock"), "").unwrap();
        assert_eq!(unpacked(cache.path()).unwrap(), None);
        fs::create_dir(run.join("ab12")).unwrap();
        assert_eq!(unpacked(cache.path()).unwrap(), Some(run.join("ab12")));
    }
}
