//! Compare generated programs with `CPython` on the programs in
//! `benches/programs`.
//!
//! Run it with:
//!
//! ```text
//! cargo bench -p ferropy --bench programs [-- [RUNS] [FILTER]]
//! ```
//!
//! The benchmark uses `python3` from `PATH`, which must be a release ferropy
//! supports, and emits each program for that release. It checks that both
//! outputs match, then reports the fastest of `RUNS` runs of each, along with
//! the time ferropy takes to check and emit the program and the time `rustc`
//! takes to build it. A `FILTER` runs only the programs whose names contain it.

use std::{
    env, fs,
    path::Path,
    process::{Command, Output},
    time::{Duration, Instant},
};

use serde_json::Value;

const PROGRAMS: [&str; 5] = ["numeric", "strings", "containers", "globals", "locals"];

fn main() {
    // Cargo passes `--bench` and any name filter to every benchmark target.
    let mut runs = 5;
    let mut filter = None;
    for arg in env::args().skip(1).filter(|arg| !arg.starts_with('-')) {
        match arg.parse::<usize>() {
            Ok(count) => runs = count,
            Err(_) => filter = Some(arg),
        }
    }
    let python =
        run(Command::new("python3")
            .args(["-c", "import sys; print('%d.%d' % sys.version_info[:2])"]));
    let python = python.trim();
    let runtime = runtime_args();
    let dir = tempfile::tempdir().unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/programs");

    println!("CPython {python}, fastest of {runs} runs");
    println!(
        "{:<12} {:>10} {:>10} {:>8} {:>10} {:>10}",
        "program", "cpython", "ferropy", "speedup", "emit", "rustc"
    );
    for name in PROGRAMS.into_iter().filter(|name| {
        filter
            .as_ref()
            .is_none_or(|filter| name.contains(filter.as_str()))
    }) {
        let script = source.join(format!("{name}.py"));
        let (emitted, emit) = timed(|| {
            run(Command::new(env!("CARGO_BIN_EXE_ferropy"))
                .args(["--emit-rust", "--python-version", python])
                .arg(&script))
        });
        let code = dir.path().join(format!("{name}.rs"));
        let binary = dir.path().join(name);
        fs::write(&code, emitted).unwrap();
        let ((), rustc) = timed(|| {
            run(Command::new("rustc")
                .args(&runtime)
                .arg("--edition=2024")
                .arg(&code)
                .arg("-o")
                .arg(&binary));
        });

        let expected = run(Command::new("python3").arg(&script));
        assert_eq!(run(&mut Command::new(&binary)), expected, "{name}");
        let cpython = fastest(runs, || run(Command::new("python3").arg(&script)));
        let native = fastest(runs, || run(&mut Command::new(&binary)));
        println!(
            "{name:<12} {:>10} {:>10} {:>7.1}x {:>10} {:>10}",
            millis(cpython),
            millis(native),
            cpython.as_secs_f64() / native.as_secs_f64(),
            millis(emit),
            millis(rustc),
        );
    }
}

fn run(command: &mut Command) -> String {
    let Output {
        status,
        stdout,
        stderr,
    } = command.output().unwrap();
    assert!(
        status.success(),
        "{command:?}: {}",
        String::from_utf8_lossy(&stderr)
    );
    String::from_utf8(stdout).unwrap()
}

fn timed<T>(f: impl FnOnce() -> T) -> (T, Duration) {
    let start = Instant::now();
    let value = f();
    (value, start.elapsed())
}

fn fastest(runs: usize, mut f: impl FnMut() -> String) -> Duration {
    (0..runs)
        .map(|_| timed(&mut f).1)
        .min()
        .expect("RUNS is positive")
}

fn millis(duration: Duration) -> String {
    format!("{} ms", duration.as_millis())
}

// Build the optimized runtime and return the `rustc` arguments that link it,
// as the codegen tests do for `FERROPY_OPTIMIZED=1`.
fn runtime_args() -> Vec<String> {
    let output = run(Command::new(env!("CARGO")).args([
        "build",
        "--locked",
        "--offline",
        "--release",
        "--message-format=json",
        "-p",
        "ferropy-runtime",
    ]));
    let mut args = vec!["-Copt-level=3".to_owned()];
    for line in output.lines() {
        let message: Value = serde_json::from_str(line).unwrap();
        let Some(files) = message["filenames"].as_array() else {
            continue;
        };
        for file in files
            .iter()
            .filter_map(Value::as_str)
            .filter(|f| Path::new(f).extension().is_some_and(|ext| ext == "rlib"))
        {
            if message["target"]["name"] == "ferropy_runtime" {
                args.push(format!("--extern=ferropy_runtime={file}"));
            } else {
                let dir = Path::new(file).parent().unwrap();
                args.push(format!("-Ldependency={}", dir.display()));
            }
        }
    }
    args
}
