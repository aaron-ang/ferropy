use std::{
    collections::BTreeSet,
    fs,
    path::{self, Path},
};

use indoc::indoc;

use super::{
    Program, Results, Shard, Verdict,
    compare::{Behavior, Mismatch},
    count_units,
    fallback::{Build, Units},
    manifest::Manifest,
    merge,
    profile::Profile,
    report::{self, Report},
};

#[test]
fn counts_units_with_ferropy() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("pkg")).unwrap();
    fs::write(
        dir.path().join("pkg/a.py"),
        "import b\n\n\ndef f() -> int:\n    return b.g()\n",
    )
    .unwrap();
    fs::write(
        dir.path().join("pkg/b.py"),
        "def g() -> int:\n    return 1\n",
    )
    .unwrap();
    assert_eq!(count_units(dir.path(), "pkg/a.py", 14).unwrap(), 4);
}

#[test]
fn shards_cover_every_program_once() {
    let paths: Vec<String> = (0..10).map(|index| format!("p{index}.py")).collect();
    let mut covered: Vec<String> = (1..=3)
        .flat_map(|index| {
            format!("{index}/3")
                .parse::<Shard>()
                .unwrap()
                .select(paths.clone())
        })
        .collect();
    covered.sort();
    let mut expected = paths;
    expected.sort();
    assert_eq!(covered, expected);
}

#[test]
fn rejects_shards_out_of_range() {
    for text in ["0/3", "4/3", "1/0", "1", "a/b"] {
        assert!(text.parse::<Shard>().is_err(), "{text}");
    }
}

fn program(path: &str) -> Program {
    Program {
        path: path.to_owned(),
        verdict: Verdict::Accepted,
        everywhere: true,
        build: Build::Failed(String::new()),
        missing_data: Vec::new(),
        profile: Profile::default(),
        units: Some(1),
    }
}

fn write(dir: &Path, shard: &str, commit: &str, paths: &[&str]) {
    fs::create_dir_all(dir).unwrap();
    let results = Results {
        shard: Some(shard.parse().unwrap()),
        commit: commit.to_owned(),
        python_version: "3.14".to_owned(),
        programs: paths.iter().copied().map(program).collect(),
    };
    fs::write(
        dir.join("programs.json"),
        serde_json::to_string(&results).unwrap(),
    )
    .unwrap();
}

fn merged(shards: &[(&str, &str, &[&str])]) -> Result<Vec<String>, String> {
    let dir = tempfile::tempdir().unwrap();
    let dirs: Vec<_> = shards
        .iter()
        .enumerate()
        .map(|(index, (shard, commit, paths))| {
            let path = dir.path().join(index.to_string());
            write(&path, shard, commit, paths);
            path
        })
        .collect();
    let dir = dir.path().display().to_string();
    merge(&dirs)
        .map(|results| {
            results
                .programs
                .into_iter()
                .map(|program| program.path)
                .collect()
        })
        .map_err(|error| error.to_string().replace(&dir, "<dir>"))
}

#[test]
fn merges_shards_by_path() {
    assert_eq!(
        merged(&[
            ("2/2", "abc", &["b.py", "d.py"]),
            ("1/2", "abc", &["a.py", "c.py"])
        ])
        .unwrap(),
        ["a.py", "b.py", "c.py", "d.py"]
    );
}

#[test]
fn rejects_incomplete_or_inconsistent_shards() {
    let sep = path::MAIN_SEPARATOR;
    for (shards, error) in [
        (
            &[("1/2", "abc", &["a.py"][..]), ("2/2", "def", &["b.py"][..])][..],
            format!(
                "<dir>{sep}1{sep}programs.json checked Python 3.14 at def, not Python 3.14 at abc"
            ),
        ),
        (
            &[("1/2", "abc", &["a.py"][..])][..],
            "shard 2/2 is missing".to_owned(),
        ),
        (
            &[("1/2", "abc", &["a.py"][..]), ("1/2", "abc", &["a.py"][..])][..],
            format!("<dir>{sep}1{sep}programs.json repeats shard 1/2"),
        ),
        (
            &[("1/2", "abc", &["a.py"][..]), ("2/3", "abc", &["b.py"][..])][..],
            format!("<dir>{sep}1{sep}programs.json holds shard 2/3, not a shard of 2"),
        ),
    ] {
        assert_eq!(merged(shards), Err(error));
    }
}

#[test]
fn warns_about_entries_that_no_longer_apply() {
    let manifest: Manifest = toml::from_str(indoc! {r#"
        repository = ""

        [varying]
        "gone.py" = "prints a time"
        "kept.py" = "prints a time"

        [add-data]
        "gone.py" = ["words.txt=."]
        "kept.py" = ["words.txt=."]
        "moved.py" = ["words.txt=."]
    "#})
    .unwrap();
    let programs = [Program {
        missing_data: vec!["words.txt".to_owned()],
        ..program("kept.py")
    }];
    let report = Report::new(&manifest, "", "3.14", &programs, 0, &BTreeSet::new()).unwrap();
    assert_eq!(
        report.outdated(),
        [
            "`gone.py`: the corpus has no such program",
            "`moved.py`: the corpus has no such program",
            "`kept.py`: the corpus has no data source `words.txt`",
        ]
    );
}

#[test]
fn lists_unit_counts_and_failures_beyond_the_ranked_rows() {
    let mut programs = (0..50)
        .map(|i| program(&format!("{i}.py")))
        .collect::<Vec<_>>();
    programs[0].build = Build::Built {
        behavior: Behavior::Identical,
        fallback: None,
    };
    programs[1].units = None;
    programs[1].build = Build::Built {
        behavior: Behavior::Identical,
        fallback: Some(Units {
            native: 0,
            source: 4,
        }),
    };
    programs[49].units = None;
    programs[49].build = Build::Built {
        behavior: Behavior::Mismatch(Mismatch::Stdout),
        fallback: Some(Units {
            native: 2,
            source: 3,
        }),
    };
    let results = Results {
        shard: None,
        commit: String::new(),
        python_version: "3.14".to_owned(),
        programs,
    };
    let mut md = String::new();
    report::units(&mut md, &results);
    assert!(md.contains("| `0.py` | 1 | 0 | identical |"));
    assert!(md.contains("| `1.py` | 0 | 4 | identical |"));
    assert_eq!(md.matches("build failed").count(), 47);
    assert!(md.ends_with("| `49.py` | 2 | 3 | stdout |\n\n</details>\n"));
}
