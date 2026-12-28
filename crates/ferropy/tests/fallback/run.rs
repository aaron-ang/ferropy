//! The temporary files of `ferropy run`.

use std::{
    fs,
    io::{BufRead as _, BufReader, Read as _},
    path::Path,
    process::Stdio,
    time::Duration,
};

use indoc::{formatdoc, indoc};

#[cfg(unix)]
use crate::support::Program;
use crate::support::{self, per_release};

per_release!(free_threaded:
    run_paths_survive_concurrent_builds,
    failed_runs_remove_temporary_files,
);

#[cfg(unix)]
per_release!(default:
    interrupted_runs_remove_temporary_files,
    next_run_removes_the_files_of_a_killed_run,
);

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
        command.args([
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
    // Any other run may remove the file once the program exits.
    let held = fs::File::open(&lock).unwrap();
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
    held.lock().unwrap();
    drop(held);
    let output = run().stdin(Stdio::null()).output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(!executable.parent().unwrap().exists());
    assert!(!lock.exists());
}
