//! Compare generated programs with `CPython` on the programs in `programs`.
//! It times separate processes, which `CodSpeed` cannot simulate, so it is an
//! example rather than a benchmark.
//!
//! Run it with:
//!
//! ```text
//! cargo run --release -p ferropy-benchmark --example programs [-- [RUNS] [FILTER]]
//! ```
//!
//! It builds ferropy in release mode and uses `python3` from `PATH`, which
//! must be a release ferropy supports, and emits each program for that
//! release. It checks that both outputs match, then reports the fastest of
//! `RUNS` runs of each, along with the time `ferropy check` takes to check
//! and emit the program and the time `ferropy build` then takes to compile
//! it. A `FILTER` runs only the programs whose names contain it.

use std::{
    env, fs,
    path::Path,
    process::{Command, Output},
    time::{Duration, Instant},
};

const PROGRAMS: [&str; 10] = [
    "numeric",
    "calls",
    "strings",
    "containers",
    "arguments",
    "lists",
    "globals",
    "constants",
    "locals",
    "sets",
];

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
    let dir = tempfile::tempdir().unwrap();
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let source = manifest.join("programs");
    // Reuse one target directory across runs, so the runtime compiles once.
    let target = manifest.join("../../target/ferropy-benchmark");
    let executable = escargot::CargoBuild::new()
        .manifest_path(manifest.join("../../Cargo.toml"))
        .package("ferropy")
        .bin("ferropy")
        .release()
        .run()
        .unwrap();
    let ferropy = |command: &str, name: &str| {
        let mut ferropy = executable.command();
        ferropy
            .current_dir(dir.path())
            .env("CARGO_TARGET_DIR", &target)
            .env("CARGO_NET_OFFLINE", "true")
            .args([command, "--python-version", python])
            .arg(format!("{name}.py"));
        ferropy
    };

    println!("CPython {python}, fastest of {runs} runs");
    println!(
        "{:<12} {:>10} {:>10} {:>8} {:>10} {:>10}",
        "program", "cpython", "ferropy", "speedup", "check", "build"
    );
    for name in PROGRAMS.into_iter().filter(|name| {
        filter
            .as_ref()
            .is_none_or(|filter| name.contains(filter.as_str()))
    }) {
        let script = source.join(format!("{name}.py"));
        fs::copy(&script, dir.path().join(format!("{name}.py"))).unwrap();
        // Resolve the runtime's dependencies to the workspace lockfile.
        let package = dir.path().join(".ferropy").join(name);
        fs::create_dir_all(&package).unwrap();
        fs::copy(
            manifest.join("../../Cargo.lock"),
            package.join("Cargo.lock"),
        )
        .unwrap();
        let binary = dir
            .path()
            .join(format!("{name}{}", env::consts::EXE_SUFFIX));
        let (_, emit) = timed(|| run(&mut ferropy("check", name)));
        let (_, build) = timed(|| run(ferropy("build", name).arg("-o").arg(&binary)));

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
            millis(build),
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
