// The integration tests follow the Testing rules in AGENTS.md. These checks
// catch the shortcuts that let tests drift apart: each names the shared
// helper to use instead.

use std::{
    fs,
    path::{Path, PathBuf},
};

// The Rust sources of the integration tests, by path relative to `tests/`,
// without the fixtures, which are inputs.
fn sources() -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let mut paths = Vec::new();
    collect(&root, &mut paths);
    paths
        .into_iter()
        .map(|path| {
            let name = path.strip_prefix(&root).unwrap().to_str().unwrap();
            let name = name.replace('\\', "/");
            (name, fs::read_to_string(&path).unwrap())
        })
        .collect()
}

fn collect(dir: &Path, paths: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            if path.file_name().unwrap() != "fixtures" {
                collect(&path, paths);
            }
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            paths.push(path);
        }
    }
}

// The lines of the sources other than `owner` that `matches`, as
// `file:line: text`.
fn uses(owner: &str, matches: impl Fn(&str) -> bool) -> Vec<String> {
    let mut found = Vec::new();
    for (name, source) in sources() {
        if name == owner || name == "conventions.rs" {
            continue;
        }
        for (number, line) in source.lines().enumerate() {
            if matches(line) {
                found.push(format!("{name}:{}: {}", number + 1, line.trim()));
            }
        }
    }
    found
}

#[test]
fn releases_come_from_per_release() {
    let found = uses("support/release.rs", |line| {
        line.contains("test_python") || line.contains("fn ") && line.contains("_3_1")
    });
    assert!(
        found.is_empty(),
        "generate per-release tests with support::per_release!, which \
         gates them on FERROPY_TEST_PYTHON:\n{}",
        found.join("\n")
    );
}

#[test]
fn cpython_starts_through_support() {
    let found = uses("support/cpython.rs", |line| {
        [
            "FERROPY_TEST_CPYTHON",
            "Command::new(\"py",
            "Command::new(format!(\"python",
        ]
        .iter()
        .any(|pattern| line.contains(pattern))
    });
    assert!(
        found.is_empty(),
        "start CPython with support::cpython, which finds each release:\n{}",
        found.join("\n")
    );
}

#[test]
fn snapshots_take_their_test_names() {
    let mut found = Vec::new();
    for (name, source) in sources() {
        if name == "conventions.rs" {
            continue;
        }
        for (start, _) in source.match_indices("assert_snapshot!(") {
            let arguments = &source[start + "assert_snapshot!(".len()..];
            if arguments.trim_start().starts_with('"') {
                let number = source[..start].matches('\n').count() + 1;
                found.push(format!("{name}:{number}"));
            }
        }
    }
    assert!(
        found.is_empty(),
        "give each snapshot its own test and let insta name it after the \
         test:\n{}",
        found.join("\n")
    );
}

// Unit tests live in `src/<module>/tests.rs`, declared at the end of their
// module, rather than inline.
#[test]
fn unit_tests_live_beside_their_module() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut paths = Vec::new();
    collect(crates, &mut paths);
    let mut misplaced = Vec::new();
    for path in &paths {
        let relative = path.strip_prefix(crates).unwrap();
        if !relative.components().any(|part| part.as_os_str() == "src") {
            continue;
        }
        let source = fs::read_to_string(path).unwrap();
        let lines: Vec<_> = source.lines().map(str::trim).collect();
        let last = lines.iter().rposition(|line| !line.is_empty());
        for (number, line) in lines.iter().enumerate() {
            let inline = line.contains("mod test") && line.ends_with('{');
            let early = line.ends_with("mod tests;") && Some(number) != last;
            if inline || early {
                misplaced.push(format!("crates/{}:{}", relative.display(), number + 1));
            }
        }
    }
    assert!(
        misplaced.is_empty(),
        "move these tests to tests.rs, declared at the end of their module: {misplaced:#?}"
    );
}
