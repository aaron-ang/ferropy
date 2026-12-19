//! Check every program of the corpus with `ferropy check`, build it with
//! `ferropy build` and compare the binary with `CPython`, then
//! report the acceptance, build and identity rates, the constructs that
//! reject programs, what stops builds, how binaries differ from `CPython`, and
//! the modules programs import.
//!
//! Package markers (`__init__.py`) and pytest files are not programs, so the
//! report leaves them out; vendoring keeps the markers of vendored programs'
//! directories.

mod check;
mod compare;
mod fallback;
mod fetch;
mod manifest;
mod profile;
mod report;

use std::{
    fs::{self, File},
    io::{BufReader, BufWriter},
    mem,
    path::{Path, PathBuf},
    str::FromStr,
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, ValueEnum};
use ferropy::codegen;
use ruff_db::system::SystemPathBuf;
use ruff_python_ast::PythonVersion;
use serde::{Deserialize, Serialize};

use check::Verdict;
use fallback::{Build, Environment};
use manifest::Manifest;
use profile::Profile;
use report::Report;

/// The Python releases ferropy supports, as `SUPPORTED` in
/// `crates/ferropy/src/python_version.rs` lists them. The differential test
/// compares programs on each.
const RELEASES: [&str; 5] = ["3.11", "3.12", "3.13", "3.14", "3.15"];

/// How to build programs the strict gate rejects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum, Deserialize, Serialize)]
enum Backend {
    Source,
    Mixed,
}

#[derive(Parser)]
pub(crate) struct Args {
    /// Write report.md to this directory [default: target/corpus]
    #[arg(long, value_name = "DIR")]
    out: Option<PathBuf>,
    /// Run fallback programs from source or compile eligible units natively
    #[arg(long, value_enum, default_value_t = Backend::Mixed, conflicts_with = "merge")]
    backend: Backend,
    /// Check programs for this Python release
    #[arg(long, value_name = "X.Y", default_value = "3.14")]
    python_version: String,
    /// Vendor the programs accepted for every supported release, with the
    /// modules beside them that they import, for the differential test
    #[arg(long)]
    sync: bool,
    /// Check every Nth program from the Ith, counting from 1, and write
    /// their results to programs.json instead of the report
    #[arg(long, value_name = "I/N", conflicts_with = "sync")]
    shard: Option<Shard>,
    /// Write the report from the programs.json that `--shard` wrote to each
    /// of these directories, instead of checking programs
    #[arg(long, value_name = "DIR", num_args = 1.., conflicts_with_all = ["sync", "shard"])]
    merge: Vec<PathBuf>,
    /// Run this ferropy binary instead of building one
    #[arg(long, value_name = "PATH")]
    ferropy: Option<PathBuf>,
}

/// The `I`th of `N` slices of the corpus, as `--shard I/N` names it.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize, Serialize)]
struct Shard {
    /// From 0.
    index: usize,
    count: usize,
}

impl Shard {
    /// The programs of this shard among `paths`. Taking every Nth spreads
    /// each directory's programs over the shards.
    fn select(self, paths: Vec<String>) -> Vec<String> {
        paths
            .into_iter()
            .skip(self.index)
            .step_by(self.count)
            .collect()
    }
}

impl FromStr for Shard {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let (index, count) = text
            .split_once('/')
            .and_then(|(index, count)| Some((index.parse().ok()?, count.parse().ok()?)))
            .filter(|&(index, count): &(usize, usize)| (1..=count).contains(&index))
            .ok_or_else(|| format!("expected I/N with 1 <= I <= N, not {text}"))?;
        Ok(Self {
            index: index - 1,
            count,
        })
    }
}

/// A corpus program's verdict, its fallback build, and the modules it
/// imports.
#[derive(Deserialize, Serialize)]
struct Program {
    path: String,
    verdict: Verdict,
    /// Whether every supported release accepts the program, as the
    /// differential test needs.
    everywhere: bool,
    build: Build,
    profile: Profile,
    /// How many units the program has when the strict gate accepts it, all
    /// of them native. A rejected program's build warning states how many
    /// of its units run from source. `None` too when counting fails. The
    /// count comes from the ferropy that xtask links, not from `--ferropy`.
    units: Option<usize>,
}

/// The programs of one shard, as programs.json holds them.
#[derive(Deserialize, Serialize)]
struct Results {
    /// The shard, or none for the whole corpus.
    shard: Option<Shard>,
    backend: Backend,
    commit: String,
    python_version: String,
    programs: Vec<Program>,
}

/// Check the corpus and write its report, or one shard's results.
///
/// # Errors
///
/// Returns an error if the corpus cannot be fetched, its dependencies cannot
/// be installed, ferropy cannot be built or run, the shards' results cannot
/// be read or disagree, or the report or results cannot be written.
pub(crate) fn run(args: &Args) -> Result<()> {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let workspace = fs::canonicalize(&workspace)
        .with_context(|| format!("cannot resolve {}", workspace.display()))?;
    let manifest = Manifest::load(&workspace)?;
    let target = workspace.join("target/corpus");
    let out = args.out.clone().unwrap_or_else(|| target.clone());
    fs::create_dir_all(&out).with_context(|| format!("cannot create {}", out.display()))?;
    if !args.merge.is_empty() {
        let results = merge(&args.merge)?;
        return report(&manifest, &results, &out, None);
    }

    let minor = args
        .python_version
        .strip_prefix("3.")
        .and_then(|minor| minor.parse::<u8>().ok())
        .ok_or_else(|| anyhow!("Python release must be 3.X: {}", args.python_version))?;
    if !RELEASES.contains(&args.python_version.as_str()) {
        bail!(
            "Python {} is not supported; choose one of {}",
            args.python_version,
            RELEASES.join(", ")
        );
    }
    let checkout = target.join("checkout");
    let commit = fetch::checkout(&manifest.repository, &checkout)?;
    // ferropy runs in the checkout, so a relative path would not resolve.
    let ferropy = match &args.ferropy {
        Some(ferropy) => fs::canonicalize(ferropy)
            .with_context(|| format!("cannot resolve {}", ferropy.display()))?,
        None => check::build_ferropy(&workspace)?,
    };
    let environment = Environment::create(&target.join("venv"), &checkout, &args.python_version)?;

    let mut paths = programs(&checkout)?;
    if let Some(shard) = args.shard {
        paths = shard.select(paths);
    }
    eprintln!("Checking and building {} programs", paths.len());
    let programs = parallel(&paths, |path| {
        // Both write the program's package, so they run in turn.
        let verdict = check::check(&ferropy, &checkout, path, &args.python_version)?;
        let accepted = matches!(verdict, Verdict::Accepted);
        let everywhere =
            accepted && accepted_everywhere(&ferropy, &checkout, path, &args.python_version)?;
        // A failed count leaves the program without one rather than ending
        // the run, as a failed ferropy run only fails its own program.
        let units = accepted
            .then(|| count_units(&checkout, path, minor))
            .and_then(|count| {
                count
                    .inspect_err(|error| eprintln!("warning: {error:#}"))
                    .ok()
            });
        Ok(Program {
            path: path.clone(),
            verdict,
            everywhere,
            build: fallback::build(
                &ferropy,
                &checkout,
                path,
                &args.python_version,
                &environment,
                args.backend,
            )?,
            profile: profile::profile(&checkout, path, minor)?,
            units,
        })
    })?;
    let results = Results {
        shard: args.shard,
        backend: args.backend,
        commit,
        python_version: args.python_version.clone(),
        programs,
    };
    if args.shard.is_some() {
        let path = out.join("programs.json");
        let file =
            File::create(&path).with_context(|| format!("cannot create {}", path.display()))?;
        serde_json::to_writer(BufWriter::new(file), &results)
            .with_context(|| format!("cannot write {}", path.display()))?;
        println!("Wrote {}", path.display());
        return Ok(());
    }
    report(
        &manifest,
        &results,
        &out,
        args.sync.then_some(checkout.as_path()),
    )
}

// Whether every supported release other than `python` accepts the program
// at `path`, as `python` does.
fn accepted_everywhere(ferropy: &Path, checkout: &Path, path: &str, python: &str) -> Result<bool> {
    for release in RELEASES.into_iter().filter(|release| *release != python) {
        if !matches!(
            check::check(ferropy, checkout, path, release)?,
            Verdict::Accepted
        ) {
            eprintln!("Not vendoring {path}: rejected for Python {release}");
            return Ok(false);
        }
    }
    Ok(true)
}

// How many units the program at `path` in `checkout` has for Python
// 3.`minor`, as ferropy counts them.
fn count_units(checkout: &Path, path: &str, minor: u8) -> Result<usize> {
    let entry = SystemPathBuf::from_path_buf(checkout.join(path))
        .map_err(|path| anyhow!("path is not valid UTF-8: {}", path.display()))?;
    codegen::count_units(&entry, Some(PythonVersion { major: 3, minor }))
        .with_context(|| format!("cannot count the units of {path}"))
}

// The results in each of `dirs`, which must hold every shard of one corpus
// once, sorted by path.
fn merge(dirs: &[PathBuf]) -> Result<Results> {
    let mut shards = Vec::new();
    for dir in dirs {
        let path = dir.join("programs.json");
        let file = File::open(&path).with_context(|| format!("cannot open {}", path.display()))?;
        let results: Results = serde_json::from_reader(BufReader::new(file))
            .with_context(|| format!("cannot read {}", path.display()))?;
        shards.push((path, results));
    }
    let Some((_, first)) = shards.first() else {
        bail!("no results to merge");
    };
    let (commit, python_version) = (first.commit.clone(), first.python_version.clone());
    let backend = first.backend;
    let count = first.shard.map_or(0, |shard| shard.count);
    let mut seen = vec![false; count];
    let mut programs = Vec::new();
    for (path, results) in shards {
        if results.backend != backend {
            bail!("{} used a different fallback backend", path.display());
        }
        if (&results.commit, &results.python_version) != (&commit, &python_version) {
            bail!(
                "{} checked Python {} at {}, not Python {python_version} at {commit}",
                path.display(),
                results.python_version,
                results.commit,
            );
        }
        let shard = match results.shard {
            Some(shard) if shard.count == count => shard,
            Some(shard) => bail!(
                "{} holds shard {}/{}, not a shard of {count}",
                path.display(),
                shard.index + 1,
                shard.count
            ),
            None => bail!("{} holds the whole corpus, not a shard", path.display()),
        };
        if mem::replace(&mut seen[shard.index], true) {
            bail!(
                "{} repeats shard {}/{count}",
                path.display(),
                shard.index + 1
            );
        }
        programs.extend(results.programs);
    }
    if let Some(missing) = seen.iter().position(|seen| !seen) {
        bail!("shard {}/{count} is missing", missing + 1);
    }
    programs.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Results {
        shard: None,
        backend,
        commit,
        python_version,
        programs,
    })
}

// Write the report of `results` to `out`, after vendoring the programs
// accepted everywhere from `checkout` if given.
fn report(
    manifest: &Manifest,
    results: &Results,
    out: &Path,
    checkout: Option<&Path>,
) -> Result<()> {
    let everywhere: Vec<_> = results
        .programs
        .iter()
        .filter(|program| program.everywhere)
        .collect();
    let vendorable = manifest.vendorable(
        everywhere
            .iter()
            .map(|program| (program.path.as_str(), program.profile.siblings.as_slice())),
    );
    if let Some(checkout) = checkout {
        manifest.vendor(checkout, &vendorable)?;
    }
    let report = Report::new(
        manifest,
        &results.commit,
        &results.python_version,
        &results.programs,
        everywhere.len(),
        &vendorable,
    )?;
    let markdown = out.join("report.md");
    let mut contents = report.markdown();
    report::units(&mut contents, results);
    fs::write(&markdown, contents)
        .with_context(|| format!("cannot write {}", markdown.display()))?;
    println!("{}", report.summary());
    println!("Wrote {}", markdown.display());
    Ok(())
}

/// The corpus's programs by path from `root`, with `/` separators, sorted.
fn programs(root: &Path) -> Result<Vec<String>> {
    fn walk(dir: &Path, prefix: &str, paths: &mut Vec<String>) -> Result<()> {
        let entries =
            fs::read_dir(dir).with_context(|| format!("cannot read {}", dir.display()))?;
        for entry in entries {
            let entry = entry?;
            let name = entry.file_name();
            let name = name
                .to_str()
                .ok_or_else(|| anyhow!("Path is not valid UTF-8: {}", entry.path().display()))?;
            // Skip `.git` and the packages `ferropy check` writes.
            if name.starts_with('.') {
                continue;
            }
            let path = format!("{prefix}{name}");
            if entry.file_type()?.is_dir() {
                walk(&entry.path(), &format!("{path}/"), paths)?;
            } else if is_program(name) {
                paths.push(path);
            }
        }
        Ok(())
    }
    let mut paths = Vec::new();
    walk(root, "", &mut paths)?;
    paths.sort();
    Ok(paths)
}

fn is_program(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".py") else {
        return false;
    };
    !(stem == "__init__"
        || stem == "conftest"
        || stem.starts_with("test_")
        || stem.ends_with("_test"))
}

/// Map `items` with `f` on every available core, keeping their order.
fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Result<R> + Sync) -> Result<Vec<R>> {
    let next = AtomicUsize::new(0);
    let results = Mutex::new(Vec::with_capacity(items.len()));
    let workers = thread::available_parallelism().map_or(1, usize::from);
    thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                loop {
                    let index = next.fetch_add(1, Ordering::Relaxed);
                    let Some(item) = items.get(index) else {
                        break;
                    };
                    let result = f(item);
                    results.lock().unwrap().push((index, result));
                }
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    results.sort_by_key(|(index, _)| *index);
    results.into_iter().map(|(_, result)| result).collect()
}

#[cfg(test)]
mod tests;
