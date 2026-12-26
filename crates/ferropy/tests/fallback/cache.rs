#[cfg(unix)]
#[path = "../../host/src/unpack/staging.rs"]
mod staging;

use std::{
    env,
    fs::{self, File},
    path::{Path, PathBuf},
    process::Stdio,
    thread,
};

use etcetera::BaseStrategy as _;
use indoc::{formatdoc, indoc};

#[cfg(target_os = "linux")]
use crate::support::Program;
use crate::support::{self, per_release};

#[cfg(unix)]
use super::common::build_natively;
use super::common::{HELLO, assert_same, build, cpython, native, run, unpacked};

per_release!(free_threaded:
    unpacks_once,
    preserves_working_directory_files,
    shares_the_standard_library,
    cleans_only_inactive_entries,
    archives_the_standard_library_reproducibly,
    builds_one_program_concurrently,
);

per_release!(default:
    unpacks_once_when_runs_race,
    reports_a_cache_it_cannot_write,
);

#[cfg(target_os = "linux")]
per_release!(free_threaded:
    runs_from_a_cache_with_a_path_delimiter,
);

#[cfg(any(windows, target_os = "macos"))]
per_release!(free_threaded:
    rejects_a_cache_that_splits_its_home,
);

#[cfg(unix)]
per_release!(default:
    reuses_prelinked_interpreter,
);

#[cfg(unix)]
per_release!(validates_cache_permissions);

fn stdlib_archives(dir: &Path, python: &str) -> Vec<PathBuf> {
    let cache = env::var_os("FERROPY_CACHE_DIR")
        .filter(|cache| !cache.is_empty())
        .map_or_else(
            || {
                etcetera::choose_base_strategy()
                    .unwrap()
                    .cache_dir()
                    .join("ferropy")
            },
            |cache| dir.join(cache),
        );
    let Ok(builds) = fs::read_dir(cache.join("python")) else {
        return Vec::new();
    };
    let prefix = format!("stdlib-{}-", env!("CARGO_PKG_VERSION"));
    let (version, free_threaded) = python
        .strip_suffix('t')
        .map_or((python, false), |version| (version, true));
    let mut archives = Vec::new();
    for build in builds {
        let build = build.unwrap().path();
        let name = build.file_name().unwrap().to_string_lossy().into_owned();
        if !build.is_dir()
            || !name.starts_with(&format!("cpython-{version}."))
            || name.contains("freethreaded") != free_threaded
        {
            continue;
        }
        for file in fs::read_dir(&build).unwrap() {
            let file = file.unwrap().path();
            let name = file.file_name().unwrap().to_string_lossy();
            if name.starts_with(&prefix) && name.ends_with(".zip") {
                archives.push(file);
            }
        }
    }
    archives
}

// A file that the test removes from a shared directory even if it fails.
// Tests of one release may run at once, so another may remove it first.
struct Stray(PathBuf);

impl Drop for Stray {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

// The standard library's archive depends only on the `CPython` build, not
// on the pycs that runs of its interpreter leave in it.
fn archives_the_standard_library_reproducibly(python: &str) {
    let dir = support::test_dir();
    let write = || {
        for archive in stdlib_archives(&dir, python) {
            // A concurrent build may have removed it first.
            let _ = fs::remove_file(archive);
        }
        build(&dir, [("hello.py", HELLO)], python);
        // Another checkout's ferropy may keep its own archive there, and
        // its test may remove one at any time, but this build wrote the
        // newest. One that the other checkout writes just after this build
        // makes the test fail falsely, which is rare enough to accept.
        let archive = stdlib_archives(&dir, python)
            .into_iter()
            .filter_map(|archive| {
                let modified = fs::metadata(&archive).ok()?.modified().ok()?;
                Some((modified, archive))
            })
            .max()
            .expect("the build keeps no standard library archive")
            .1;
        let bytes = fs::read(&archive).unwrap();
        (bytes, archive)
    };
    let (first, archive) = write();
    let build = archive.parent().unwrap();
    let metadata: serde_json::Value =
        serde_json::from_slice(&fs::read(build.join("python/PYTHON.json")).unwrap()).unwrap();
    let cache = build
        .join("python")
        .join(metadata["python_paths"]["stdlib"].as_str().unwrap())
        .join("__pycache__");
    fs::create_dir_all(&cache).unwrap();
    let tag = metadata["python_implementation_cache_tag"]
        .as_str()
        .unwrap();
    let stray = Stray(cache.join(format!("ferropy_test_stray.{tag}.pyc")));
    fs::write(&stray.0, b"stray").unwrap();
    let second = write().0;
    drop(stray);
    assert!(
        second == first,
        "{python}: the standard library archives differ"
    );
}

fn preserves_working_directory_files(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let cache = dir.join("cache");
    let names = [".complete", ".complete.tmp"];
    for name in names {
        fs::write(dir.join(name), name).unwrap();
    }
    for _ in 0..2 {
        let output = run(native(&binary)
            .current_dir(&dir)
            .env("FERROPY_CACHE_DIR", &cache));
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        for name in names {
            assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), name);
        }
    }
}

fn unpacks_once(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let cache = dir.join("cache");
    let modified = || {
        let [(unpacked, _)] = &unpacked(&cache)[..] else {
            panic!("the binary unpacks into more than one directory");
        };
        fs::metadata(unpacked.join("program/__main__.py"))
            .unwrap()
            .modified()
            .unwrap()
    };
    let mut first = None;
    for _ in 0..2 {
        let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
            "hello\n"
        );
        assert_eq!(*first.get_or_insert_with(modified), modified());
    }
    let [(unpacked, files)] = &unpacked(&cache)[..] else {
        panic!("the binary unpacks into more than one directory");
    };
    for file in files {
        fs::remove_file(unpacked.join(file)).unwrap();
    }
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "hello\n"
    );
}

// Two different programs can start together with an empty cache. Losing
// only the shared interpreter home should not invalidate either program.
fn shares_the_standard_library(python: &str) {
    let dir = support::test_dir();
    let cache = dir.join("cache");
    let programs = [
        ("one.py", HELLO),
        (
            "two.py",
            indoc! {"
                def untyped(value):
                    return value

                print(untyped(2))
            "},
        ),
    ];
    let runs = programs.map(|entry| {
        let binary = build(&dir, [entry], python);
        let expected = cpython(python, &dir, entry.0, &[]);
        (binary, expected)
    });
    let start = |path: &Path| {
        let mut command = native(path);
        command.env("FERROPY_CACHE_DIR", &cache);
        thread::spawn(move || run(&mut command))
    };
    let children = runs.each_ref().map(|(binary, _)| start(binary));
    for (child, (_, expected)) in children.into_iter().zip(&runs) {
        assert_same(python, &child.join().unwrap(), expected);
    }
    let homes = || {
        fs::read_dir(cache.join("stdlib"))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| path.is_dir())
            .collect::<Vec<_>>()
    };
    let [home] = &homes()[..] else {
        panic!("expected one shared standard library")
    };
    let programs = unpacked(&cache);
    assert_eq!(programs.len(), 2);
    for (path, _) in &programs {
        assert!(!path.join("lib").exists() && !path.join("Lib").exists());
    }
    fs::remove_dir_all(home).unwrap();
    for (binary, expected) in runs {
        assert_same(python, &start(&binary).join().unwrap(), &expected);
        assert!(home.join(".complete").is_file());
    }
    assert_eq!(unpacked(&cache), programs);
}

// An older host may still be running without holding a shared lock.
#[test]
fn clean_preserves_unmanaged_entries() {
    #[cfg(unix)]
    use std::os::unix::fs as unix_fs;

    let dir = support::test_dir();
    let legacy = dir.join("run").join("a".repeat(64));
    fs::create_dir_all(&legacy).unwrap();
    fs::write(legacy.with_extension("lock"), "").unwrap();
    fs::write(legacy.join(".complete"), "").unwrap();
    let unrelated = dir.join("stdlib").join("b".repeat(64));
    fs::create_dir_all(&unrelated).unwrap();
    fs::write(unrelated.join(".complete"), "ferropy-1").unwrap();
    #[cfg(unix)]
    unix_fs::symlink(
        legacy.with_extension("lock"),
        unrelated.with_extension("lock"),
    )
    .unwrap();
    let result = support::stdout(
        support::ferropy(&dir)
            .env("FERROPY_CACHE_DIR", ".")
            .arg("clean"),
    );
    assert_eq!(result.trim(), "Removed 0 cache entries");
    assert!(legacy.join(".complete").is_file());
    assert!(unrelated.join(".complete").is_file());
}

// A run that was killed leaves its temporary executable and an unlocked
// lock file. One that is still running holds its lock.
#[test]
fn clean_removes_abandoned_temporary_executables() {
    let dir = support::test_dir();
    let leave = |dir: &Path, name: &str| {
        fs::create_dir_all(dir.join(name)).unwrap();
        fs::write(dir.join(name).join("app"), "").unwrap();
        fs::write(dir.join(format!("{name}.lock")), "app").unwrap();
    };
    let tmp = dir.join("tmp");
    leave(&tmp, "killed");
    leave(&tmp, "running");
    fs::create_dir(tmp.join("unlocked")).unwrap();
    leave(&dir.join("other"), "killed");
    let running = File::open(tmp.join("running.lock")).unwrap();
    running.lock().unwrap();
    let result = support::stdout(
        support::ferropy(&dir)
            .env("FERROPY_CACHE_DIR", ".")
            .arg("clean"),
    );
    assert_eq!(result.trim(), "Removed 1 cache entry");
    assert!(!tmp.join("killed").exists());
    assert!(!tmp.join("killed.lock").exists());
    assert!(tmp.join("running/app").is_file());
    assert!(tmp.join("unlocked").is_dir());
    assert!(dir.join("other/killed/app").is_file());
    assert!(dir.join("other/killed.lock").is_file());
    drop(running);
}

// An active binary still needs its program and its shared interpreter for
// late imports. Another program using that interpreter can be cleaned.
fn cleans_only_inactive_entries(python: &str) {
    use std::io::{BufRead as _, BufReader};

    let dir = support::test_dir();
    let cache = dir.join("cache");
    let clean = || {
        support::stdout(
            support::ferropy(&dir)
                .env("FERROPY_CACHE_DIR", &cache)
                .arg("clean"),
        )
    };
    assert_eq!(clean().trim(), "Removed 0 cache entries");
    for name in ["python", "target", "run/unrelated"] {
        fs::create_dir_all(cache.join(name)).unwrap();
    }
    let idle = build(&dir, [("hello.py", HELLO)], python);
    let run_idle = || run(native(&idle).env("FERROPY_CACHE_DIR", &cache));
    let expected = cpython(python, &dir, "hello.py", &[]);
    assert_same(python, &run_idle(), &expected);
    let program = [
        (
            "waits.py",
            indoc! {"
                import sys
                print('ready', flush=True)
                sys.stdin.read()
                import fractions, later
                print(fractions.Fraction(later.VALUE, 2))
            "},
        ),
        ("later.py", "VALUE = 3\n"),
    ];
    let active = build(&dir, program, python);
    let mut child = native(&active)
        .env("FERROPY_CACHE_DIR", &cache)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    assert_eq!(lines.next().unwrap().unwrap(), "ready");
    assert_eq!(clean().trim(), "Removed 1 cache entry");
    drop(child.stdin.take());
    assert_eq!(lines.next().unwrap().unwrap(), "3/2");
    assert!(child.wait().unwrap().success());
    assert_eq!(clean().trim(), "Removed 2 cache entries");
    assert_eq!(clean().trim(), "Removed 0 cache entries");
    for name in ["python", "target", "run/unrelated"] {
        assert!(cache.join(name).is_dir());
    }
    assert_same(python, &run_idle(), &expected);
}

// Builds that run together each copy out the binary of the source they
// read. Sources with the same stem share `.ferropy/app`, where each build
// writes its binary before copying it to `-o`. Two builds rarely overlap
// there, while eight often do without the build lock.
fn builds_one_program_concurrently(python: &str) {
    let dir = support::test_dir();
    let build = |index| {
        let input = format!("app.{index}");
        let name = format!("app{index}");
        let source = formatdoc! {"
            def untyped(x):
                return x

            print(untyped('{name}'))
        "};
        fs::write(dir.join(&input), source).unwrap();
        let output = dir.join(support::exe(&name));
        let build = support::ferropy(&dir)
            .env_remove("VIRTUAL_ENV")
            .env_remove("CONDA_PREFIX")
            .args(["build", "--python-version", python])
            .args([&input, "-o"])
            .arg(&output)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        (build, input, output)
    };
    let builds: Vec<_> = (0..8).map(build).collect();
    for (build, input, output) in builds {
        let build = build.wait_with_output().unwrap();
        assert!(
            build.status.success(),
            "{python}: {}",
            String::from_utf8_lossy(&build.stderr)
        );
        let native = run(&mut native(&output));
        assert_same(python, &native, &cpython(python, &dir, &input, &[]));
    }
}

// A binary that cannot unpack into its cache names the directory. The
// message is checked for a fragment because it holds the test's path.
fn reports_a_cache_it_cannot_write(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let cache = dir.join("cache");
    fs::write(&cache, "").unwrap();
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        error.starts_with(&format!(
            "Fatal Python error: cannot unpack the program into {}",
            cache.join("run").display()
        )),
        "{error}"
    );
}

// Explicit path configuration must survive delimiters in both the interpreter
// and program directories, including fresh worker initialization.
#[cfg(target_os = "linux")]
fn runs_from_a_cache_with_a_path_delimiter(python: &str) {
    let dir = support::test_dir();
    let program = Program::fixture("fallback/cache_delimiter", "probe.py");
    let binary = build(&dir, &program, python);
    let cache = dir.join("cache:one");
    // A split home must not let site process a different installation.
    let shadow = dir.join("cache");
    for site in [
        "Lib/site-packages".to_owned(),
        format!("lib/python{python}/site-packages"),
    ] {
        let site = shadow.join(site);
        fs::create_dir_all(&site).unwrap();
        fs::write(site.join("planted.pth"), "import sys; print('planted')\n").unwrap();
    }
    for method in super::common::START_METHODS {
        for warning in [
            "ignore::DeprecationWarning",
            "ignore::getpass.GetPassWarning",
            "ignore::sysconfig.SomeWarning",
        ] {
            let expected = run(support::cpython(python)
                .current_dir(&dir)
                // Safe-path mode otherwise omits the fixture's bundled helper.
                .env("PYTHONPATH", &*dir)
                .env_remove("PYTHONHOME")
                .envs(super::common::FLAGS.iter().copied())
                .env("PYTHONWARNINGS", warning)
                .arg(program.entry())
                .args([method, "unset"]));
            let absent = dir.join("absent");
            for home in [None, Some(Path::new("")), Some(absent.as_path())] {
                let mut command = native(&binary);
                command
                    .env("FERROPY_CACHE_DIR", &cache)
                    .env_remove("PYTHONHOME")
                    .env("PYTHONPATH", &absent)
                    .env("PYTHONPLATLIBDIR", "absent")
                    .envs(super::common::FLAGS.iter().copied())
                    .env("PYTHONWARNINGS", warning)
                    .arg(method);
                if let Some(home) = home {
                    command.env("PYTHONHOME", home).arg(home);
                } else {
                    command.arg("unset");
                }
                let actual = run(&mut command);
                assert_same(python, &actual, &expected);
                assert!(actual.status.success());
            }
        }
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn rejects_a_cache_that_splits_its_home(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let delimiter = if cfg!(windows) { ';' } else { ':' };
    let cache = dir.join(format!("cache{delimiter}one"));
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(
        error.starts_with(&format!(
            "Fatal Python error: the cache directory {} holds `{delimiter}`",
            cache.display()
        )),
        "{error}"
    );
    assert!(!cache.exists());
}

// Runs that start together on an empty cache all run the program and leave
// one copy of it, as do runs that find a copy without its marker.
fn unpacks_once_when_runs_race(python: &str) {
    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let cache = dir.join("cache");
    let race = || {
        let runs: Vec<_> = (0..8)
            .map(|_| {
                let mut command = native(&binary);
                command.env("FERROPY_CACHE_DIR", &cache);
                thread::spawn(move || run(&mut command))
            })
            .collect();
        for output in runs {
            let output = output.join().unwrap();
            assert_eq!(
                String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
                "hello\n",
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let [(unpacked, _)] = &unpacked(&cache)[..] else {
            panic!("the runs unpack into more than one directory");
        };
        unpacked.clone()
    };
    let unpacked = race();
    fs::remove_file(unpacked.join(".complete")).unwrap();
    race();
}

// The host and each mixed program run the build script in different Cargo
// packages. Changing the native body should relink only the program.
#[cfg(unix)]
fn reuses_prelinked_interpreter(python: &str) {
    let dir = support::test_dir();
    build(&dir, [("hello.py", HELLO)], python);
    let objects = || {
        let mut found = Vec::new();
        for host in fs::read_dir(support::target().join("ferropy/hosts")).unwrap() {
            let host = host.unwrap();
            let name = host.file_name();
            let name = name.to_string_lossy();
            if !host.path().is_dir()
                || !name.starts_with(&format!("cpython-{python}."))
                || name.contains("freethreaded")
            {
                continue;
            }
            for file in fs::read_dir(host.path()).unwrap() {
                let file = file.unwrap();
                if file.path().extension().is_some_and(|ext| ext == "o") {
                    found.push((file.path(), file.metadata().unwrap().modified().unwrap()));
                }
            }
        }
        found.sort();
        found
    };
    let initial = objects();
    assert!(!initial.is_empty(), "host did not prelink CPython");
    for increment in [1, 2] {
        let source = formatdoc! {"
            def add(x: int) -> int:
                return x + {increment}

            def untyped(x):
                return x

            print(untyped(add(40)))
        "};
        let binary = build_natively(&dir, [("add.py", source.as_str())], python, "2 of its 3");
        assert_same(
            python,
            &run(&mut native(&binary)),
            &cpython(python, &dir, "add.py", &[]),
        );
        assert_eq!(objects(), initial);
    }
}

#[cfg(unix)]
fn validates_cache_permissions(python: &str) {
    use std::os::unix::fs::{self as unix_fs, MetadataExt as _, PermissionsExt as _};

    let dir = support::test_dir();
    let binary = build(&dir, [("hello.py", HELLO)], python);
    let private = tempfile::Builder::new()
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()
        .unwrap();
    let cache = private.path().join("cache");
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    for path in [&cache, &cache.join("run"), &cache.join("stdlib")] {
        assert_eq!(fs::metadata(path).unwrap().mode() & 0o777, 0o700);
    }
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o775)).unwrap();
    let output = run(native(&binary)
        .env("FERROPY_CACHE_DIR", &cache)
        .env("FS_MISTRUST_DISABLE_PERMISSIONS_CHECKS", "1"));
    assert!(!output.status.success());
    // The diagnostic includes the cache's temporary path.
    assert!(String::from_utf8_lossy(&output.stderr).contains("unsafe cache directory"));
    fs::set_permissions(&cache, fs::Permissions::from_mode(0o700)).unwrap();

    let entry = unpacked(&cache).pop().unwrap().0;
    fs::remove_dir_all(&entry).unwrap();
    fs::create_dir(&entry).unwrap();
    fs::set_permissions(&entry, fs::Permissions::from_mode(0o755)).unwrap();
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(fs::metadata(&entry).unwrap().mode() & 0o777, 0o700);

    fs::set_permissions(&entry, fs::Permissions::from_mode(0o755)).unwrap();
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    assert!(!output.status.success());
    // The diagnostic includes the extraction's temporary path.
    assert!(String::from_utf8_lossy(&output.stderr).contains("unsafe cache entry"));
    fs::set_permissions(&entry, fs::Permissions::from_mode(0o700)).unwrap();

    let marker = entry.join(".complete");
    fs::set_permissions(&marker, fs::Permissions::from_mode(0o644)).unwrap();
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let outside = dir.join("outside-marker");
    fs::write(&outside, "ferropy-1").unwrap();
    fs::remove_file(&marker).unwrap();
    unix_fs::symlink(&outside, &marker).unwrap();
    let output = run(native(&binary).env("FERROPY_CACHE_DIR", &cache));
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(&outside).unwrap(), "ferropy-1");
}
