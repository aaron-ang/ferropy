//! Compare built programs with `CPython` by exit status, stdout, and stderr.
//! Runs share the corpus root and use empty stdin. Normalize program paths to
//! `<program>` and imported module directories to `<library>`.

use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read as _, Seek as _, SeekFrom},
    panic,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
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
    /// The output varies under `CPython` too, and nothing that both sides
    /// repeat differs.
    Nondeterministic,
    /// Both run for longer than the time limit.
    TimedOut,
    Mismatch(Mismatch),
}

/// The first way a built program differs from `CPython`.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Deserialize, Serialize)]
pub(super) enum Mismatch {
    BinaryTimedOut,
    CPythonTimedOut,
    ExitCode,
    Stdout,
    Stderr,
    /// The binary is wrong in only some runs, in what `CPython` repeats.
    Intermittent,
}

impl Mismatch {
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::BinaryTimedOut => "only the binary times out",
            Self::CPythonTimedOut => "only CPython times out",
            Self::ExitCode => "exit code",
            Self::Stdout => "stdout",
            Self::Stderr => "stderr",
            Self::Intermittent => "only the binary varies",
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
/// one at a time. If they still differ, both run again until `CPython`'s
/// own variation accounts for every difference or [`TIME_LIMIT`] has passed.
/// A single repeat would not do, since a time in milliseconds or a random
/// choice often repeats by chance.
///
/// Both sides of a pair share a hash seed, which gives a fallback binary
/// `CPython`'s order for sets of strings. Later pairs change the seed, since
/// native code orders sets its own way and that is no mismatch.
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
    let native = |seed| {
        run(
            Command::new(binary).env("FERROPY_CACHE_DIR", cache),
            checkout,
            seed,
        )
    };
    let cpython = |seed| run(Command::new(&environment.python).arg(path), checkout, seed);
    let (together, expected) = thread::scope(|scope| {
        let together = scope.spawn(|| native(0));
        let expected = cpython(0);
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
    let mut runs = Runs::default();
    let start = Instant::now();
    for seed in 0.. {
        let (native, expected) = (normalize(native(seed)?), normalize(cpython(seed)?));
        if seed == 0
            && let Some(behavior) = settled(native.as_ref(), expected.as_ref())
        {
            return Ok(behavior);
        }
        // Without a second run, nothing shows whether `CPython` varies.
        let first = runs.expected.finished.is_empty() && expected.is_some();
        runs.native.add(native);
        runs.expected.add(expected);
        let Some(mismatch) = runs.mismatch() else {
            return Ok(Behavior::Nondeterministic);
        };
        if start.elapsed() >= TIME_LIMIT && !first {
            return Ok(Behavior::Mismatch(mismatch));
        }
    }
    unreachable!("seeds do not run out within the time limit")
}

/// The distinct runs of each side.
#[derive(Default)]
struct Runs {
    native: Side,
    expected: Side,
}

/// The runs of one side that finished, and whether any did not, which left
/// nothing to compare.
#[derive(Default)]
struct Side {
    finished: Vec<Run>,
    timed_out: bool,
}

impl Side {
    fn add(&mut self, run: Option<Run>) {
        match run {
            None => self.timed_out = true,
            Some(run) if !self.finished.contains(&run) => self.finished.push(run),
            Some(_) => {}
        }
    }
}

impl Runs {
    /// The first way the binary differs that `CPython`'s own variation does
    /// not account for. The exit code, stdout and stderr are judged apart,
    /// so that one that varies cannot excuse another.
    fn mismatch(&self) -> Option<Mismatch> {
        let (native, expected) = (&self.native.finished, &self.expected.finished);
        if native.is_empty() {
            return Some(Mismatch::BinaryTimedOut);
        }
        if expected.is_empty() {
            return Some(Mismatch::CPythonTimedOut);
        }
        let exits = |run: &Run| expected.iter().any(|expected| expected.code == run.code);
        differs(Mismatch::ExitCode, native.iter().map(|run| !exits(run)))
            .or_else(|| self.stream(Mismatch::Stdout, |run| &run.stdout))
            .or_else(|| self.stream(Mismatch::Stderr, |run| &run.stderr))
            .or_else(|| {
                (self.native.timed_out && !self.expected.timed_out)
                    .then_some(Mismatch::Intermittent)
            })
    }

    /// Judge a stream. If `CPython` repeats it, any other output is wrong.
    /// Otherwise only a difference that holds between every run of the
    /// binary and every run of `CPython` counts, whether between their lines,
    /// between the fields in them, or because the binary departs from
    /// `CPython`'s output before that first varies. Anything less may be
    /// chance.
    fn stream(&self, mismatch: Mismatch, stream: fn(&Run) -> &str) -> Option<Mismatch> {
        let [native, expected] = [&self.native, &self.expected]
            .map(|side| side.finished.iter().map(stream).collect::<Vec<_>>());
        let first = expected[0];
        let Some(varies) = expected
            .iter()
            .filter_map(|run| divergence(first, run))
            .min()
        else {
            return differs(mismatch, native.iter().map(|run| *run != first));
        };
        let departs = |run: &&str| {
            divergence(run, first).is_some_and(|line| {
                // `CPython` can also repeat that it prints a line, whatever
                // it says, where the binary stops.
                line < varies
                    || line == varies
                        && lines(run).nth(line).is_none()
                        && expected.iter().all(|run| lines(run).nth(line).is_some())
            })
        };
        (separates(&native, &expected, lines)
            || separates(&native, &expected, fields)
            || native.iter().all(departs))
        .then_some(mismatch)
    }
}

/// The mismatch if the binary is `wrong` in every run, or in only some.
fn differs(mismatch: Mismatch, wrong: impl Iterator<Item = bool>) -> Option<Mismatch> {
    let wrong: Vec<_> = wrong.collect();
    if wrong.iter().all(|wrong| *wrong) {
        Some(mismatch)
    } else {
        wrong.contains(&true).then_some(Mismatch::Intermittent)
    }
}

fn lines(run: &str) -> impl Iterator<Item = &str> {
    run.split_inclusive('\n')
}

/// What stands between spaces, commas and semicolons, since a line that
/// varies can hold a field that does not.
fn fields(run: &str) -> impl Iterator<Item = &str> {
    run.split(|c: char| c.is_whitespace() || matches!(c, ',' | ';'))
}

/// Whether a difference in their `parts` holds between every run of `native`
/// and every run of `expected`: one side always prints a part that the other
/// never does, or the parts that both always print have another order or
/// number.
fn separates<'a, I: Iterator<Item = &'a str>>(
    native: &[&'a str],
    expected: &[&'a str],
    parts: fn(&'a str) -> I,
) -> bool {
    let [native, expected] = [native, expected].map(|runs| {
        runs.iter()
            .map(|run| parts(run).collect())
            .collect::<Vec<Vec<_>>>()
    });
    let [always_native, always_expected] = [&native, &expected].map(|runs| repeated(runs));
    if always_native
        .difference(&always_expected)
        .any(|part| never(&expected, part))
        || always_expected
            .difference(&always_native)
            .any(|part| never(&native, part))
    {
        return true;
    }
    let common = &always_native & &always_expected;
    let [mut native, mut expected] = [native, expected].map(|mut runs| {
        for run in &mut runs {
            run.retain(|part| common.contains(part));
        }
        runs
    });
    if differ(&native, &expected) {
        return true;
    }
    for run in native.iter_mut().chain(&mut expected) {
        run.sort_unstable();
    }
    differ(&native, &expected)
}

/// The parts that every one of `runs` has.
fn repeated<'a>(runs: &[Vec<&'a str>]) -> HashSet<&'a str> {
    let mut repeated: HashSet<_> = runs[0].iter().copied().collect();
    for run in &runs[1..] {
        let parts: HashSet<_> = run.iter().copied().collect();
        repeated.retain(|part| parts.contains(part));
    }
    repeated
}

/// Whether none of `runs` has `part`.
fn never(runs: &[Vec<&str>], part: &str) -> bool {
    !runs.iter().any(|run| run.contains(&part))
}

/// Whether each side repeats itself and the two differ.
fn differ(native: &[Vec<&str>], expected: &[Vec<&str>]) -> bool {
    let repeats = |runs: &[Vec<&str>]| runs.iter().all(|run| *run == runs[0]);
    repeats(native) && repeats(expected) && native[0] != expected[0]
}

/// The index of the first line that differs between `a` and `b`.
fn divergence(a: &str, b: &str) -> Option<usize> {
    (a != b).then(|| lines(a).zip(lines(b)).take_while(|(a, b)| a == b).count())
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
            // for programs that import it, beside the modules it bundles.
            (format!("{program}/__main__.py"), PROGRAM),
            (format!("{program}/{name}"), PROGRAM),
            (format!("{program}/"), LIBRARY),
        ]);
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

/// Run `command` from `checkout` with empty standard input and the hash seed
/// `seed`. Returns `None` past [`TIME_LIMIT`]. Output goes to files, not
/// pipes, which processes outliving the program would hold open.
fn run(command: &mut Command, checkout: &Path, seed: u32) -> Result<Option<Output>> {
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    let status = command
        .current_dir(checkout)
        .env("PYTHONHASHSEED", seed.to_string())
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
