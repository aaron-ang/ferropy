use std::{
    fs::{self, File},
    io::{BufRead as _, BufReader, Read as _},
    path::Path,
    process::{Command, Stdio},
    time::Duration,
};

use indoc::{formatdoc, indoc};

use crate::differential;
use crate::native;
#[cfg(unix)]
use crate::support::Program;
use crate::support::{self, RELEASES};

#[test]
fn build_and_run_commands() {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    let ferropy = |command: &str, source: &str| {
        fs::write(dir.join("app.py"), source).unwrap();
        let mut ferropy = differential::ferropy(&dir, command);
        ferropy.args(["app.py", "--", "extra"]).output().unwrap()
    };

    let output = ferropy("run", "print(1 // 0)\n");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("ZeroDivisionError:"), "{error}");
    let binary = dir.join(support::exe("app"));
    assert!(!binary.exists());

    // Only `run` takes program arguments.
    let output = ferropy("build", "print(6 * 7)\n");
    assert!(
        !output.status.success() && String::from_utf8(output.stderr).unwrap().contains("Usage:"),
    );
    let mut build = support::ferropy(&dir);
    build.arg("app.py");
    if !native::optimized() {
        build.arg("--debug");
    }
    let output = build.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let output = Command::new(binary).output().unwrap();
    assert_eq!(output.stdout, support::text_mode("42\n").as_bytes());

    fs::create_dir(dir.join("bin")).unwrap();
    let output = build.args(["-o", "bin"]).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let output = Command::new(dir.join("bin").join(support::exe("app")))
        .output()
        .unwrap();
    assert_eq!(output.stdout, support::text_mode("42\n").as_bytes());
}

// Distinct sources with the same stem make the race observable without
// changing a file while a build reads it. Both write .ferropy/app/src/main.rs.
#[test]
fn concurrent_builds_keep_their_own_outputs() {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    let builds = [("app.py", "first"), ("app", "second")].map(|(input, name)| {
        fs::write(dir.join(input), format!("print('{name}')\n")).unwrap();
        let output = dir.join(support::exe(name));
        let build = differential::ferropy(&dir, "build")
            .args([input, "-o"])
            .arg(&output)
            .spawn()
            .unwrap();
        (build, output, name)
    });
    for (mut build, output, name) in builds {
        assert!(build.wait().unwrap().success());
        assert_eq!(
            support::stdout(&mut Command::new(output)),
            support::text_mode(&format!("{name}\n"))
        );
    }
}

// `check` writes the package a build compiles, so it waits for a build of
// the same program and says so. The test holds the build's lock itself, so
// it names the lock file the build uses.
#[test]
fn check_waits_for_a_build_of_its_program() {
    let dir = support::test_dir();
    fs::write(dir.join("app.py"), "print(42)\n").unwrap();
    let package = dir.join(".ferropy").join("app");
    fs::create_dir_all(&package).unwrap();
    let lock = File::create(package.join(".ferropy.lock")).unwrap();
    lock.lock().unwrap();
    let mut check = differential::ferropy(&dir, "check")
        .arg("app.py")
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stderr = BufReader::new(check.stderr.take().unwrap());
    let mut line = String::new();
    stderr.read_line(&mut line).unwrap();
    assert_eq!(line.trim_end(), "waiting for another build of app");
    assert!(!package.join("src").exists());
    drop(lock);
    let mut rest = String::new();
    stderr.read_to_string(&mut rest).unwrap();
    assert!(check.wait().unwrap().success(), "{rest}");
    assert!(package.join("src").join("main.rs").exists());
}

#[test]
fn build_rejects_a_missing_output_directory() {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    fs::write(dir.join("app.py"), "print(42)\n").unwrap();
    let output = differential::ferropy(&dir, "build")
        .args(["-o", "missing/app", "app.py"])
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(
        !output.status.success() && error.contains("the directory missing does not exist"),
        "{error}"
    );
    assert!(!dir.join("missing").exists());
}

// A package directory runs as its `__main__.py`, which imports the modules
// beside it as `python app/` does, and its binary is named after the
// directory.
#[test]
fn package_directory_builds_its_main_module() {
    const MAIN: &str = indoc! {"
        import helper

        print(helper.double(21), __name__)
    "};
    let dir = support::test_dir();
    fs::create_dir_all(dir.join("app")).unwrap();
    fs::create_dir(dir.join("bin")).unwrap();
    fs::write(dir.join("app/__main__.py"), MAIN).unwrap();
    fs::write(
        dir.join("app/helper.py"),
        indoc! {"
            def double(n: int) -> int:
                return n * 2
        "},
    )
    .unwrap();
    support::lock(&dir.join("app"), "app");

    // The default output `./app` is the package itself, except on Windows,
    // where the binary is `app.exe`.
    let output = differential::ferropy(&dir, "build")
        .arg("app")
        .output()
        .unwrap();
    let error = String::from_utf8(output.stderr).unwrap();
    if cfg!(windows) {
        assert!(output.status.success(), "{error}");
    } else {
        assert!(
            !output.status.success() && error.contains("would replace the input"),
            "{error}"
        );
    }

    let binary = dir.join("bin").join(support::exe("app"));
    for version in RELEASES {
        let output = differential::ferropy(&dir.join("bin"), "build")
            .args(["--python-version", version, "../app/"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let python = differential::cpython(version, &dir.join("app"));
        let native = Command::new(&binary).output().unwrap();
        assert!(python.status.success() && native.status.success());
        assert_eq!(
            native.stdout,
            support::text_mode("42 __main__\n").as_bytes(),
            "{version}"
        );
        assert_eq!(native.stdout, python.stdout, "{version}");
    }
    assert!(dir.join("app/.ferropy/app/src/main.rs").exists());

    let output = differential::ferropy(&dir, "build")
        .args(["app", "-o", "app/__main__.py"])
        .output()
        .unwrap();
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(
        fs::read(dir.join("app/__main__.py")).unwrap(),
        MAIN.as_bytes()
    );
}

support::per_release!(free_threaded: run_paths_survive_concurrent_builds);

fn run_paths_survive_concurrent_builds(release: &str) {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    for (input, message, wait) in [("app.py", "first", true), ("app", "second", false)] {
        fs::write(
            dir.join(input),
            formatdoc! {"
                import sys
                print({message:?}, flush=True)
                print(sys.executable, flush=True)
                if {wait}:
                    sys.stdin.readline()
                print('done')
            ", wait = if wait { "True" } else { "False" }},
        )
        .unwrap();
    }
    let run = |input| {
        let mut command = support::ferropy(&dir);
        command.args([
            "run",
            "--backend",
            "source",
            "--debug",
            "--python-version",
            release,
            input,
        ]);
        command
    };
    let mut first = run("app.py")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(first.stdout.take().unwrap());
    let mut message = String::new();
    stdout.read_line(&mut message).unwrap();
    assert_eq!(message.trim_end(), "first");
    let mut path = String::new();
    stdout.read_line(&mut path).unwrap();
    let second = support::run_within(&mut run("app"), Duration::from_secs(300));
    let second = second.unwrap();
    assert!(second.status.success(), "{second:?}");
    let second = String::from_utf8(second.stdout).unwrap();
    let paths = [path.trim_end(), second.lines().nth(1).unwrap()];
    assert_ne!(paths[0], paths[1]);
    assert!(Path::new(paths[0]).exists());
    assert!(!Path::new(paths[1]).parent().unwrap().exists());
    drop(first.stdin.take());
    let mut rest = String::new();
    stdout.read_to_string(&mut rest).unwrap();
    assert!(first.wait().unwrap().success());
    assert!(!Path::new(paths[0]).parent().unwrap().exists());
    for (input, actual) in [
        ("app.py", format!("{message}{path}{rest}")),
        ("app", second),
    ] {
        let expected = support::stdout(support::cpython(release).current_dir(&dir).arg(input));
        let without_executable = |output: &str| {
            output
                .lines()
                .enumerate()
                .filter(|(index, _)| *index != 1)
                .map(|(_, line)| line.to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(without_executable(&actual), without_executable(&expected));
    }
    assert_eq!(rest, support::text_mode("done\n"));
}

support::per_release!(free_threaded: failed_runs_remove_temporary_files);

fn failed_runs_remove_temporary_files(release: &str) {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    fs::write(
        dir.join("app.py"),
        indoc! {"
            import sys

            print(sys.executable)
            sys.exit(23)
        "},
    )
    .unwrap();
    let output = support::ferropy(&dir)
        .args([
            "run",
            "--debug",
            "--backend",
            "source",
            "--python-version",
            release,
            "app.py",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(23), "{output:?}");
    let path = String::from_utf8(output.stdout).unwrap();
    assert!(!Path::new(path.trim_end()).parent().unwrap().exists());
}

#[cfg(unix)]
support::per_release!(["3.14" python_3_14]: interrupted_runs_remove_temporary_files);

#[cfg(unix)]
fn interrupted_runs_remove_temporary_files(release: &str) {
    let dir = support::test_dir();
    Program::fixture("run_signals", "program.py").write(&dir);
    support::lock(&dir, "program");
    let ferropy = support::ferropy(&dir);
    let output = support::cpython(release)
        .current_dir(&dir)
        .arg("check.py")
        .arg(ferropy.get_program())
        .arg(release)
        .envs(ferropy.get_envs().map(|(key, value)| (key, value.unwrap())))
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8(output.stdout).unwrap().trim(), "verified");
}

#[cfg(unix)]
support::per_release!(["3.14" python_3_14]: next_run_removes_the_files_of_a_killed_run);

// A killed `ferropy run` cannot remove its temporary files. The program it
// started keeps them while it runs, and the next run removes them after.
#[cfg(unix)]
fn next_run_removes_the_files_of_a_killed_run(release: &str) {
    let dir = support::test_dir();
    support::lock(&dir, "app");
    fs::write(
        dir.join("app.py"),
        indoc! {"
            import sys

            print(sys.executable, flush=True)
            sys.stdin.readline()
        "},
    )
    .unwrap();
    let run = || {
        let mut command = support::ferropy(&dir);
        command.env("FERROPY_CACHE_DIR", support::cache()).args([
            "run",
            "--backend",
            "source",
            "--debug",
            "--python-version",
            release,
            "app.py",
        ]);
        command
    };
    let mut killed = run()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(killed.stdout.take().unwrap());
    let mut executable = String::new();
    stdout.read_line(&mut executable).unwrap();
    let executable = Path::new(executable.trim_end());
    let lock = executable.parent().unwrap().with_extension("lock");
    // Waiting closes the child's stdin, which the program still reads.
    let stdin = killed.stdin.take();
    killed.kill().unwrap();
    killed.wait().unwrap();

    let output = run().stdin(Stdio::null()).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(executable.is_file());

    drop(stdin);
    stdout.read_to_string(&mut String::new()).unwrap();
    // The program closes its output before the lock as it exits.
    File::open(&lock).unwrap().lock().unwrap();
    let output = run().stdin(Stdio::null()).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(!executable.parent().unwrap().exists());
    assert!(!lock.exists());
}
