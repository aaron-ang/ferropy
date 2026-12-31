use std::{
    env,
    fs::{self, File},
    io::{self, BufRead as _, BufReader, ErrorKind, Read},
    iter, mem, panic,
    path::Path,
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

#[cfg(windows)]
use indoc::indoc;

pub fn stdout(command: &mut Command) -> String {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("cannot run {command:?}: {error}"));
    assert!(
        output.status.success(),
        // MSVC reports its errors on stdout.
        "{command:?}: {}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

// Close the read end before the child starts, avoiding a race with its writes.
pub fn closed_stdout(command: &mut Command) -> Output {
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    command.stdout(writer).output().unwrap()
}

#[cfg(windows)]
pub fn detached_status(command: &Command, python: &str) -> i32 {
    let mut launcher = super::cpython(python);
    for (name, value) in command.get_envs() {
        if let Some(value) = value {
            launcher.env(name, value);
        } else {
            launcher.env_remove(name);
        }
    }
    let output = stdout(
        launcher
            .env_remove("PYTHONUNBUFFERED")
            .args([
                "-c",
                indoc! {"
                    import subprocess, sys
                    print(subprocess.run(
                        sys.argv[1:], creationflags=subprocess.DETACHED_PROCESS,
                        close_fds=True,
                    ).returncode)
                "},
            ])
            .arg(command.get_program())
            .args(command.get_args()),
    );
    output.trim().parse().unwrap()
}

pub fn close_stdout_after_line(command: &mut Command) -> Output {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut reader = BufReader::new(child.stdout.take().unwrap());
    let mut line = Vec::new();
    reader.read_until(b'\n', &mut line).unwrap();
    drop(reader);
    let mut output = child.wait_with_output().unwrap();
    output.stdout = line;
    output
}

pub fn combined_output(command: &mut Command, path: &Path) -> Output {
    let file = File::create(path).unwrap();
    let mut output = command
        .stdout(file.try_clone().unwrap())
        .stderr(file)
        .output()
        .unwrap();
    output.stdout = fs::read(path).unwrap();
    output
}

/// The arguments and standard input that one run of a program gets.
#[derive(Clone, Copy, Debug, Default)]
pub struct Invocation<'a> {
    pub args: &'a [&'a str],
    pub stdin: &'a [u8],
}

// Run `command` with the arguments and standard input of `invocation`, and
// capture its output. The input is written from a thread, so a process that
// exits without reading it cannot block the caller.
pub fn run_with(command: &mut Command, invocation: Invocation) -> Output {
    let mut child = command
        .args(invocation.args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("cannot run {command:?}: {error}"));
    let mut stdin = child.stdin.take().unwrap();
    let input = invocation.stdin.to_vec();
    let writer = thread::spawn(move || {
        // A broken pipe means the program stopped reading, which is its choice.
        let _ = io::Write::write_all(&mut stdin, &input);
    });
    let output = child.wait_with_output().unwrap();
    writer.join().unwrap();
    output
}

// Run `command` with empty standard input until it and every process that
// holds its pipes finish, or return its stderr so far once it runs for
// longer than `limit`, a hang guard far above any run that belongs in a
// test.
pub fn run_within(command: &mut Command, limit: Duration) -> Result<Output, String> {
    supervise(command.stdin(Stdio::null()), limit, None)
}

// Run `command` as `run_within` does, but write `input` to its standard input
// once its standard output holds `ready`.
pub fn write_once_ready(
    command: &mut Command,
    ready: &str,
    input: &[u8],
    limit: Duration,
) -> Result<Output, String> {
    supervise(command.stdin(Stdio::piped()), limit, Some((ready, input)))
}

fn supervise(
    command: &mut Command,
    limit: Duration,
    handshake: Option<(&str, &[u8])>,
) -> Result<Output, String> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|error| panic!("cannot run {command:?}: {error}"));
    let stdout = drain(child.stdout.take().unwrap());
    let stderr = drain(child.stderr.take().unwrap());
    let start = Instant::now();
    let expired = |child: &mut Child| {
        if start.elapsed() > limit {
            child.kill().ok();
            child.wait().ok();
            return Some(String::from_utf8_lossy(&stderr.0.lock().unwrap()).into_owned());
        }
        thread::sleep(Duration::from_millis(10));
        None
    };
    if let Some((ready, input)) = handshake {
        let mut stdin = child.stdin.take().unwrap();
        while !String::from_utf8_lossy(&stdout.0.lock().unwrap()).contains(ready)
            && !stdout.1.is_finished()
        {
            if let Some(stderr) = expired(&mut child) {
                return Err(format!("no {ready:?} within {limit:?}: {stderr}"));
            }
        }
        let input = input.to_vec();
        // The input is written from a thread, so that the limit also holds for
        // a process that does not read it.
        thread::spawn(move || {
            // A broken pipe means the program stopped reading, which is its choice.
            let _ = io::Write::write_all(&mut stdin, &input);
        });
    }
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if let Some(stderr) = expired(&mut child) {
            return Err(stderr);
        }
    };
    // Workers that outlive the process keep its pipes open.
    while !(stdout.1.is_finished() && stderr.1.is_finished()) {
        if let Some(stderr) = expired(&mut child) {
            return Err(stderr);
        }
    }
    // A reader that failed has panicked; fail the test with its panic
    // rather than return the output it read so far.
    let take = |(bytes, reader): (Arc<Mutex<Vec<u8>>>, JoinHandle<()>)| {
        if let Err(panic) = reader.join() {
            panic::resume_unwind(panic);
        }
        mem::take(&mut *bytes.lock().unwrap())
    };
    Ok(Output {
        status,
        stdout: take(stdout),
        stderr: take(stderr),
    })
}

// Read `pipe` to its end on a thread. Each chunk is stored as it arrives,
// so a run past its limit still shows its output so far.
fn drain(mut pipe: impl Read + Send + 'static) -> (Arc<Mutex<Vec<u8>>>, JoinHandle<()>) {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let shared = Arc::clone(&bytes);
    let reader = thread::spawn(move || {
        let mut chunk = [0; 4096];
        loop {
            match pipe.read(&mut chunk) {
                Ok(0) => break,
                Ok(count) => shared.lock().unwrap().extend_from_slice(&chunk[..count]),
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => panic!("cannot read the output: {error}"),
            }
        }
    });
    (bytes, reader)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    pub stdout: String,
    pub code: Option<i32>,
    pub error: String,
}

impl Outcome {
    pub fn of(output: &Output) -> Self {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!stderr.contains("panicked"), "{stderr}");
        Self {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            code: output.status.code(),
            error: stderr.lines().last().unwrap_or_default().to_owned(),
        }
    }
}

// The first lines that differ, since a program can print thousands.
pub fn first_differences(native: &str, python: &str) -> String {
    let (mut native, mut python) = (native.split('\n'), python.split('\n'));
    iter::from_fn(|| match (native.next(), python.next()) {
        (None, None) => None,
        lines => Some(lines),
    })
    .enumerate()
    .filter(|(_, (native, python))| native != python)
    .take(20)
    .map(|(index, (native, python))| {
        format!(
            "line {}\n  native:  {}\n  CPython: {}\n",
            index + 1,
            native.unwrap_or("(none)"),
            python.unwrap_or("(none)")
        )
    })
    .collect::<Vec<_>>()
    .concat()
}

pub fn exe(name: &str) -> String {
    format!("{name}{}", env::consts::EXE_SUFFIX)
}

// Text as a program writes it in text mode, with the platform's line ends.
pub fn text_mode(text: &str) -> String {
    if cfg!(windows) {
        text.replace('\n', "\r\n")
    } else {
        text.to_owned()
    }
}
