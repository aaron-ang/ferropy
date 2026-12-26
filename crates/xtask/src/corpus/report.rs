//! Aggregate the programs' verdicts, builds and imports, ranked by how many
//! programs each entry affects, and render them as Markdown.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt::{Display, Write as _},
    hash::Hash,
};

use anyhow::Result;

use super::{
    Program, RELEASES, Results,
    check::Verdict,
    compare::{Behavior, Mismatch},
    fallback::Build,
    manifest::Manifest,
    profile::Module,
};

const ROWS: usize = 40;

pub(super) struct Report {
    repository: String,
    commit: String,
    python: String,
    programs: usize,
    accepted: usize,
    /// Programs accepted for every supported release.
    everywhere: usize,
    rejections: Vec<((String, String), usize)>,
    imports: Vec<(Module, usize)>,
    missing: Vec<String>,
    stale: Vec<String>,
    failures: BTreeMap<String, String>,
    built: usize,
    build_rejections: Vec<((String, String), usize)>,
    build_failures: BTreeMap<String, String>,
    /// Built programs that behave as under `CPython`.
    identical: usize,
    /// Built programs `CPython` does not repeat, or the manifest lists as
    /// varying.
    nondeterministic: usize,
    /// Built programs that time out both as binaries and under `CPython`.
    timed_out: usize,
    /// Each way built programs differ from `CPython`, with the programs.
    mismatches: Vec<(Mismatch, usize)>,
    /// Each built program that differs from `CPython`, with how.
    differing: BTreeMap<String, Mismatch>,
    /// Each entry of the manifest that no longer applies.
    outdated: Vec<String>,
}

impl Report {
    /// Aggregate `programs`, checked for `python`, of which `everywhere` are
    /// accepted for every supported release, and compare the vendored
    /// programs with `vendorable`, the ones `--sync` vendors.
    ///
    /// # Errors
    ///
    /// Returns an error if the vendored programs cannot be listed.
    pub(super) fn new(
        manifest: &Manifest,
        commit: &str,
        python: &str,
        programs: &[Program],
        everywhere: usize,
        vendorable: &BTreeSet<String>,
    ) -> Result<Self> {
        let mut rejections = HashMap::<(String, String), usize>::new();
        let mut imports = HashMap::<Module, usize>::new();
        let mut accepted = 0;
        let mut failures = BTreeMap::new();
        let mut built = 0;
        let mut build_rejections = HashMap::<(String, String), usize>::new();
        let mut build_failures = BTreeMap::new();
        let (mut identical, mut nondeterministic, mut timed_out) = (0, 0, 0);
        let mut mismatches = HashMap::<Mismatch, usize>::new();
        let mut differing = BTreeMap::new();
        for program in programs {
            match &program.build {
                Build::Built { behavior, .. } => {
                    built += 1;
                    match behavior {
                        Behavior::Identical => identical += 1,
                        Behavior::Nondeterministic => nondeterministic += 1,
                        Behavior::TimedOut => timed_out += 1,
                        Behavior::Mismatch(mismatch) => {
                            *mismatches.entry(*mismatch).or_default() += 1;
                            differing.insert(program.path.clone(), *mismatch);
                        }
                    }
                }
                Build::Rejected(rejection) => {
                    *build_rejections
                        .entry((rejection.code.clone(), rejection.construct.clone()))
                        .or_default() += 1;
                }
                Build::Failed(message) => {
                    build_failures.insert(program.path.clone(), message.clone());
                }
            }
            for module in &program.profile.imports {
                *imports.entry(module.clone()).or_default() += 1;
            }
            match &program.verdict {
                Verdict::Accepted => accepted += 1,
                Verdict::Rejected(found) => {
                    let constructs: BTreeSet<_> = found
                        .iter()
                        .map(|r| (r.code.clone(), r.construct.clone()))
                        .collect();
                    for construct in constructs {
                        *rejections.entry(construct).or_default() += 1;
                    }
                }
                Verdict::Failed(message) => {
                    failures.insert(program.path.clone(), message.clone());
                }
            }
        }
        let vendored: BTreeSet<_> = manifest.vendored()?.into_iter().collect();
        Ok(Self {
            repository: manifest.repository.clone(),
            commit: commit.to_owned(),
            python: python.to_owned(),
            programs: programs.len(),
            accepted,
            everywhere,
            rejections: ranked(rejections),
            imports: ranked(imports),
            missing: vendorable.difference(&vendored).cloned().collect(),
            stale: vendored.difference(vendorable).cloned().collect(),
            failures,
            built,
            build_rejections: ranked(build_rejections),
            build_failures,
            identical,
            nondeterministic,
            timed_out,
            mismatches: ranked(mismatches),
            differing,
            outdated: outdated(manifest, programs),
        })
    }

    /// Each entry of the manifest that no longer applies.
    pub(super) fn outdated(&self) -> &[String] {
        &self.outdated
    }

    /// One line with the acceptance, build and identity rates.
    pub(super) fn summary(&self) -> String {
        format!(
            "Accepted {} of {} programs ({}) for Python {}, {} ({}) for every supported \
             release; built {} ({}) with fallback, {} ({}) identical to CPython",
            self.accepted,
            self.programs,
            percent(self.accepted, self.programs),
            self.python,
            self.everywhere,
            percent(self.everywhere, self.programs),
            self.built,
            percent(self.built, self.programs),
            self.identical,
            percent(self.identical, self.programs),
        )
    }

    /// The report as Markdown.
    pub(super) fn markdown(&self) -> String {
        let mut md = String::new();
        let short = &self.commit[..self.commit.len().min(12)];
        let name = self.repository.trim_start_matches("https://github.com/");
        let _ = write!(
            md,
            "# Corpus acceptance report\n\n\
             `ferropy check` ran on {} programs from [{name}]({repo}) at \
             [`{short}`]({repo}/tree/{}).\n\n\
             | Python | Accepted | Rejected | Failed | Acceptance rate |\n\
             | --- | ---: | ---: | ---: | ---: |\n\
             | {} | {} | {} | {} | {} |\n\
             | {} to {} | {} | | | {} |\n",
            self.programs,
            self.commit,
            self.python,
            self.accepted,
            self.programs - self.accepted - self.failures.len(),
            self.failures.len(),
            percent(self.accepted, self.programs),
            RELEASES[0],
            RELEASES[RELEASES.len() - 1],
            self.everywhere,
            percent(self.everywhere, self.programs),
            repo = self.repository,
        );
        table(
            &mut md,
            "Rejections",
            "Constructs ranked by the programs they reject.",
            &["Construct", "Code", "Programs"],
            self.rejections.iter().map(|((code, construct), programs)| {
                vec![construct.clone(), format!("`{code}`"), programs.to_string()]
            }),
        );
        self.fallback(&mut md);
        table(
            &mut md,
            "Imports",
            "Modules ranked by the programs that import them, accepted or not.",
            &["Module", "Origin", "Programs"],
            self.imports.iter().map(|(module, programs)| {
                vec![
                    format!("`{}`", module.name),
                    module.origin.label().to_owned(),
                    programs.to_string(),
                ]
            }),
        );
        let code = |path: &String| format!("`{path}`");
        list(&mut md, "Programs to vendor", self.missing.iter().map(code));
        list(
            &mut md,
            "Vendored programs to remove",
            self.stale.iter().map(code),
        );
        list(
            &mut md,
            "Programs ferropy failed on",
            self.failures.iter().map(|(path, message)| {
                let first = message.lines().next().unwrap_or_default();
                format!("`{path}`: {first}")
            }),
        );
        md
    }

    fn fallback(&self, md: &mut String) {
        let _ = write!(
            md,
            "\n## Fallback builds\n\n\
             `ferropy build` built the programs in a virtual environment with the \
             corpus's dependencies, then each ran as the binary and under CPython, both with \
             empty stdin. Identical: exit code, stdout and stderr match after path \
             normalization. Nondeterministic: CPython's two runs differ, or `corpus.toml` lists the \
             output as varying and the exit codes match. A build bundles the data files that `corpus.toml` lists for its \
             program. Programs the strict \
             gate accepts build natively; if one raises, it reports the exception without the \
             traceback's stack, so its stderr differs. Rates are of all programs.\n\n\
             | Python | Built | Rejected | Failed | Build rate |\n\
             | --- | ---: | ---: | ---: | ---: |\n\
             | {} | {} | {} | {} | {} |\n\n\
             | Built | Identical | Nondeterministic | Both time out | Mismatched | Identical rate |\n\
             | ---: | ---: | ---: | ---: | ---: | ---: |\n\
             | {} | {} | {} | {} | {} | {} |\n",
            self.python,
            self.built,
            self.programs - self.built - self.build_failures.len(),
            self.build_failures.len(),
            percent(self.built, self.programs),
            self.built,
            self.identical,
            self.nondeterministic,
            self.timed_out,
            self.differing.len(),
            percent(self.identical, self.programs),
        );
        table(
            md,
            "Build rejections",
            "Constructs ranked by the fallback builds they stop, counting each build's first \
             error.",
            &["Construct", "Code", "Programs"],
            self.build_rejections
                .iter()
                .map(|((code, construct), programs)| {
                    vec![construct.clone(), format!("`{code}`"), programs.to_string()]
                }),
        );
        table(
            md,
            "Mismatches",
            "Built programs that differ from CPython, each counted once under its first difference.",
            &["Difference", "Programs"],
            self.mismatches.iter().map(|(mismatch, programs)| {
                vec![mismatch.label().to_owned(), programs.to_string()]
            }),
        );
        list(
            md,
            "Built programs that differ from CPython",
            self.differing
                .iter()
                .map(|(path, mismatch)| format!("`{path}`: {}", mismatch.label())),
        );
        list(md, "Outdated entries in `corpus.toml`", &self.outdated);
        list(
            md,
            "Programs the fallback build failed on",
            self.build_failures.iter().map(|(path, message)| {
                let first = message.lines().next().unwrap_or_default();
                format!("`{path}`: {first}")
            }),
        );
    }
}

/// Describe each entry of `manifest` whose program is not among `programs`,
/// and each data source that the corpus lacks.
fn outdated(manifest: &Manifest, programs: &[Program]) -> Vec<String> {
    let paths: BTreeSet<_> = programs.iter().map(|program| &program.path).collect();
    let listed: BTreeSet<_> = manifest
        .varying
        .keys()
        .chain(manifest.add_data.keys())
        .collect();
    let gone = listed
        .difference(&paths)
        .map(|path| format!("`{path}`: the corpus has no such program"));
    let missing = programs.iter().flat_map(|program| {
        program.missing_data.iter().map(|source| {
            format!(
                "`{}`: the corpus has no data source `{source}`",
                program.path
            )
        })
    });
    gone.chain(missing).collect()
}

fn ranked<K: Ord + Hash>(counts: HashMap<K, usize>) -> Vec<(K, usize)> {
    let mut rows: Vec<_> = counts.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    rows
}

fn percent(part: usize, whole: usize) -> String {
    #[expect(clippy::cast_precision_loss, reason = "counts are small")]
    let rate = if whole == 0 {
        0.0
    } else {
        part as f64 * 100.0 / whole as f64
    };
    format!("{rate:.1}%")
}

fn table(
    md: &mut String,
    title: &str,
    description: &str,
    headers: &[&str],
    rows: impl ExactSizeIterator<Item = Vec<String>>,
) {
    let total = rows.len();
    let _ = write!(md, "\n## {title}\n\n{description}");
    if total > ROWS {
        let _ = write!(md, " The top {ROWS} of {total}.");
    }
    md.push_str("\n\n");
    let rows: Vec<Vec<String>> = rows
        .take(ROWS)
        .enumerate()
        .map(|(rank, row)| {
            let cells = row.iter().map(|cell| cell.replace('|', "\\|"));
            [(rank + 1).to_string()].into_iter().chain(cells).collect()
        })
        .collect();
    let headers: Vec<&str> = ["#"].into_iter().chain(headers.iter().copied()).collect();
    let _ = writeln!(md, "| {} |", headers.join(" | "));
    md.push('|');
    for column in 0..headers.len() {
        let numeric =
            !rows.is_empty() && rows.iter().all(|row| row[column].parse::<usize>().is_ok());
        md.push_str(if numeric { " ---: |" } else { " --- |" });
    }
    md.push('\n');
    for row in rows {
        let _ = writeln!(md, "| {} |", row.join(" | "));
    }
}

fn list(md: &mut String, title: &str, items: impl IntoIterator<Item = impl Display>) {
    let mut items = items.into_iter().peekable();
    if items.peek().is_none() {
        return;
    }
    let _ = write!(md, "\n## {title}\n\n");
    for item in items {
        let _ = writeln!(md, "- {item}");
    }
}

/// Keep every path visible, including programs that never produced a binary.
pub(super) fn units(md: &mut String, results: &Results) {
    md.push_str(
        "\n## Fallback by program\n\n\
         Counts describe the compiled program and its local imports, not how often each unit runs. \
         A strict build runs entirely natively. A dash means the build produced no counts.\n\n\
         <details><summary>All programs</summary>\n\n\
         | Program | Native | Source | Result |\n\
         | --- | ---: | ---: | --- |\n",
    );
    for program in &results.programs {
        let path = program.path.replace('|', "\\|");
        let (counts, result) = match &program.build {
            Build::Built { behavior, fallback } => {
                let result = match behavior {
                    Behavior::Identical => "identical",
                    Behavior::Nondeterministic => "nondeterministic CPython",
                    Behavior::TimedOut => "both timed out",
                    Behavior::Mismatch(mismatch) => mismatch.label(),
                };
                let counts = match (fallback, program.units) {
                    (Some(units), _) => format!("{} | {}", units.native, units.source),
                    (None, Some(native)) => format!("{native} | 0"),
                    (None, None) => "- | -".to_owned(),
                };
                (counts, result)
            }
            Build::Rejected(_) => ("- | -".to_owned(), "build rejected"),
            Build::Failed(_) => ("- | -".to_owned(), "build failed"),
        };
        let _ = writeln!(md, "| `{path}` | {counts} | {result} |");
    }
    md.push_str("\n</details>\n");
}
