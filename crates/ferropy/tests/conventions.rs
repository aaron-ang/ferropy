use std::{
    fs,
    path::{Path, PathBuf},
};
#[cfg(windows)]
use std::{fs::File, os::windows::fs::OpenOptionsExt as _, panic, thread, time::Duration};

#[cfg(windows)]
mod support;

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
    let mut found = uses("support/cpython.rs", |line| {
        [
            "var_os(\"PYO3_PYTHON\")",
            "var(\"PYO3_PYTHON\")",
            "Command::new(\"py",
            "Command::new(format!(\"python",
        ]
        .iter()
        .any(|pattern| line.contains(pattern))
    });
    // The override's regression tests deliberately configure its environment.
    found.retain(|entry| !entry.starts_with("python_version/cpython.rs:"));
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

#[test]
fn codegen_does_not_import_ty() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = vec![src.join("codegen.rs")];
    collect(&src.join("codegen"), &mut paths);
    let mut found = Vec::new();
    for path in &paths {
        let relative = path.strip_prefix(&src).unwrap();
        let source = fs::read_to_string(path).unwrap();
        for (number, line) in source.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.starts_with("use ty_")
                || [
                    "ty_python_semantic",
                    "ty_python_core",
                    "ty_module_resolver",
                    "ty_vendored",
                ]
                .iter()
                .any(|crate_name| trimmed.contains(crate_name))
            {
                found.push(format!("{}:{}: {trimmed}", relative.display(), number + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "isolate ty_* semantic queries in `hir::resolve` instead of importing them in `codegen`:\n{}",
        found.join("\n")
    );
}

#[test]
fn codegen_does_not_import_ruff_ast() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut paths = vec![src.join("codegen.rs")];
    collect(&src.join("codegen"), &mut paths);
    let mut found = Vec::new();
    for path in &paths {
        let relative = path.strip_prefix(&src).unwrap();
        let source = fs::read_to_string(path).unwrap();
        for (number, line) in source.lines().enumerate() {
            let trimmed = line.trim();
            if ["ruff_python_ast", "ruff_db", "ruff_python_stdlib"]
                .iter()
                .any(|crate_name| trimmed.contains(crate_name))
            {
                found.push(format!("{}:{}: {trimmed}", relative.display(), number + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "isolate ruff AST, db, and stdlib queries in `hir` instead of importing them in `codegen`:\n{}",
        found.join("\n")
    );
}

#[test]
fn license_copies_match_the_repository() {
    let package = Path::new(env!("CARGO_MANIFEST_DIR"));
    let repository = package.join("../..");
    let mut stale = Vec::new();
    for (directory, names) in [
        (
            "crates/ferropy",
            &["LICENSE-APACHE", "LICENSE-MIT", "LICENSE-PYTHON", "NOTICE"][..],
        ),
        ("crates/ferropy/python", &["LICENSE-APACHE", "LICENSE-MIT"]),
    ] {
        for name in names {
            let original = fs::read(repository.join(name)).unwrap();
            let copy = fs::read(repository.join(directory).join(name)).unwrap();
            if original != copy {
                stale.push(format!("cp {name} {directory}/{name}"));
            }
        }
    }
    assert!(
        stale.is_empty(),
        "each published package carries its own copy of the license files, and \
         a symlink breaks on Windows checkouts; edit the file in the repository \
         root and copy it:\n{}",
        stale.join("\n")
    );
}

#[cfg(windows)]
#[test]
fn only_a_lasting_open_file_fails_cleanup() {
    let hold = |dir: &Path| {
        File::options()
            .write(true)
            .create(true)
            .truncate(true)
            .share_mode(0)
            .open(dir.join("held"))
            .unwrap()
    };

    let dir = support::test_dir();
    let file = hold(&dir);
    assert!(panic::catch_unwind(|| drop(dir)).is_err());
    drop(file);

    let dir = support::test_dir();
    let path = dir.to_path_buf();
    let file = hold(&dir);
    let release = thread::spawn(move || {
        thread::sleep(Duration::from_millis(500));
        drop(file);
    });
    drop(dir);
    assert!(!path.exists());
    release.join().unwrap();
}
