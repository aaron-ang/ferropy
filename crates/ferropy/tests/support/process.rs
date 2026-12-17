use std::{
    env,
    io::{ErrorKind, Read},
    mem, panic,
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

// Run `command` and return its stdout, failing the test with its stderr
// if it fails.
pub fn stdout(command: &mut Command) -> String {
    let output = command
        .output()
        .unwrap_or_else(|error| panic!("cannot run {command:?}: {error}"));
    assert!(
        output.status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

// Run `command` with empty standard input until it and every process that
// holds its pipes finish, or return its stderr so far once it runs for
// longer than `limit`, a hang guard far above any run that belongs in a
// test.
pub fn run_within(command: &mut Command, limit: Duration) -> Result<Output, String> {
    let mut child = command
        .stdin(Stdio::null())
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

// What a differential test compares between CPython and a native program:
// stdout, the exit status, and the last stderr line, which holds any
// uncaught exception and its message.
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

// `name` with the platform's executable suffix.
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
