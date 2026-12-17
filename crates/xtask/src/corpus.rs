//! Check every program of the corpus with `ferropy check`, build it with
//! `ferropy build --fallback` and compare the binary with `CPython`, then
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
    fs,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use anyhow::{Context, Result, anyhow, bail};
use clap::Parser;

use check::Verdict;
use fallback::{Build, Environment};
use manifest::Manifest;
use profile::Profile;
use report::Report;

/// The Python releases ferropy supports, as `SUPPORTED` in
/// `crates/ferropy/src/python_version.rs` lists them. The differential test
/// compares programs on each.
const RELEASES: [&str; 5] = ["3.11", "3.12", "3.13", "3.14", "3.15"];

#[derive(Parser)]
pub(crate) struct Args {
    /// Write report.md to this directory [default: target/corpus]
    #[arg(long, value_name = "DIR")]
    out: Option<PathBuf>,
    /// Check programs for this Python release
    #[arg(long, value_name = "X.Y", default_value = "3.14")]
    python_version: String,
    /// Vendor the programs accepted for every supported release, with the
    /// modules beside them that they import, for the differential test
    #[arg(long)]
    sync: bool,
}

/// A corpus program's verdict, its fallback build, and the modules it
/// imports.
struct Program {
    path: String,
    verdict: Verdict,
    build: Build,
    profile: Profile,
}

/// Check the corpus and write its report.
///
/// # Errors
///
/// Returns an error if the corpus cannot be fetched, its dependencies cannot
/// be installed, ferropy cannot be built or run, or the report cannot be
/// written.
pub(crate) fn run(args: &Args) -> Result<()> {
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
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let workspace = fs::canonicalize(&workspace)
        .with_context(|| format!("cannot resolve {}", workspace.display()))?;
    let manifest = Manifest::load(&workspace)?;
    let target = workspace.join("target/corpus");
    let checkout = target.join("checkout");
    let commit = fetch::checkout(&manifest.repository, &checkout)?;
    let ferropy = check::build_ferropy(&workspace)?;
    let environment = Environment::create(&target.join("venv"), &checkout, &args.python_version)?;

    let paths = programs(&checkout)?;
    eprintln!("Checking and building {} programs", paths.len());
    let programs = parallel(&paths, |path| {
        // Both write the program's package, so they run in turn.
        let verdict = check::check(&ferropy, &checkout, path, &args.python_version)?;
        Ok(Program {
            path: path.clone(),
            verdict,
            build: fallback::build(
                &ferropy,
                &checkout,
                path,
                &args.python_version,
                &environment,
            )?,
            profile: profile::profile(&checkout, path, minor)?,
        })
    })?;

    // The differential test compares a program on every release, and the
    // main pass checked one.
    let accepted: Vec<_> = programs
        .iter()
        .filter(|program| matches!(program.verdict, Verdict::Accepted))
        .collect();
    let everywhere = parallel(&accepted, |program| {
        for release in RELEASES
            .into_iter()
            .filter(|release| *release != args.python_version)
        {
            if !matches!(
                check::check(&ferropy, &checkout, &program.path, release)?,
                Verdict::Accepted
            ) {
                eprintln!(
                    "Not vendoring {}: rejected for Python {release}",
                    program.path
                );
                return Ok(None);
            }
        }
        Ok(Some(*program))
    })?;
    let everywhere: Vec<_> = everywhere.into_iter().flatten().collect();
    let vendorable = manifest.vendorable(
        everywhere
            .iter()
            .map(|program| (program.path.as_str(), program.profile.siblings.as_slice())),
    );
    if args.sync {
        manifest.vendor(&checkout, &vendorable)?;
    }
    let report = Report::new(
        &manifest,
        &commit,
        &args.python_version,
        &programs,
        everywhere.len(),
        &vendorable,
    )?;

    let out = args.out.clone().unwrap_or(target);
    fs::create_dir_all(&out).with_context(|| format!("cannot create {}", out.display()))?;
    let markdown = out.join("report.md");
    fs::write(&markdown, report.markdown())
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
