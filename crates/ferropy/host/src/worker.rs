//! Recognize the command lines that `multiprocessing` starts its workers
//! with, and IDLE its shell and the turtle demo. `sys.executable` names the
//! binary, so `CPython` runs each worker as the binary with interpreter flags
//! and `-c`. The binary acts as the interpreter only for flags and a `-c`
//! command that starts as one of those does, and only when the binary that
//! started it set the token, so a program's own arguments always reach the
//! program. IDLE's shell is the exception: since 3.13 IDLE starts it with a
//! copy of `os.environ`, which has no token, so a binary with IDLE takes that
//! exact command line for the shell's. Any other `-c` or `-m` through
//! `sys.executable` still runs the program, until mixed binaries.

use std::{
    env,
    ffi::CString,
    fs,
    path::{Path, PathBuf},
};

/// The environment variable a binary sets to its own path for the processes
/// it starts. It stays out of the program's `os.environ`, but every process
/// the program starts inherits it, unlike under `CPython`.
pub(crate) const TOKEN: &str = "FERROPY_WORKER";

/// The absolute cache path a worker inherits alongside the token. The
/// program can change directory before it starts a worker.
pub(crate) const CACHE: &str = "FERROPY_WORKER_CACHE";

// The start of each command the standard library runs with `-c`: for
// `multiprocessing`, spawn, the forkserver before and since 3.13, and the
// resource tracker; for `idlelib`, the shell and the turtle demo.
const COMMANDS: &[&str] = &[
    "from multiprocessing.spawn import spawn_main; spawn_main(",
    "from multiprocessing.forkserver import main; main(",
    "import sys; from multiprocessing.forkserver import main; main(",
    "from multiprocessing.resource_tracker import main;main(",
    "__import__('idlelib.run').run.main(",
    "from turtledemo.__main__ import main; main()",
];

// The whole commands of IDLE's shell, by the value of its `delete-exitfunc`
// option, for a shell that IDLE starts without the token.
const IDLE_SHELL: &[&str] = &[
    "__import__('idlelib.run').run.main(False)",
    "__import__('idlelib.run').run.main(True)",
];

/// Remove the worker settings before Python snapshots the environment.
/// Only a worker started by this binary uses the inherited cache.
///
/// # Safety
///
/// No other thread may read or write the environment meanwhile.
pub(crate) unsafe fn take(exe: &Path, args: &[CString]) -> (bool, Option<PathBuf>) {
    let token = env::var_os(TOKEN);
    let cache = env::var_os(CACHE).map(PathBuf::from);
    // SAFETY: the caller guarantees that no other thread uses the environment.
    unsafe {
        env::remove_var(TOKEN);
        env::remove_var(CACHE);
    }
    let worker = token.is_some_and(|token| token == exe.as_os_str()) && is_command(args);
    (worker, cache.filter(|dir| worker && dir.is_absolute()))
}

/// Return whether `args` is the command line of IDLE's shell, with the port
/// that IDLE listens on, and the standard library in `home` has IDLE. Such
/// a shell needs no token, but does not inherit the cache path either.
pub(crate) fn is_idle_shell(args: &[CString], home: &Path) -> bool {
    let Some((command, [port])) = command(args) else {
        return false;
    };
    IDLE_SHELL.contains(&command)
        && port.to_str().is_ok_and(|port| port.parse::<u16>().is_ok())
        && has_idle(home)
}

// The standard library is in `Lib` on Windows and in `lib/python3.X` elsewhere.
fn has_idle(home: &Path) -> bool {
    let shell = |stdlib: &Path| stdlib.join("idlelib").join("run.py").is_file();
    if cfg!(windows) {
        return shell(&home.join("Lib"));
    }
    fs::read_dir(home.join("lib"))
        .is_ok_and(|entries| entries.flatten().any(|entry| shell(&entry.path())))
}

fn is_command(args: &[CString]) -> bool {
    command(args)
        .is_some_and(|(command, _)| COMMANDS.iter().any(|start| command.starts_with(start)))
}

/// Split a worker's command line: the flags that
/// `subprocess._args_from_interpreter_flags` writes, then `-c` with a
/// command and its arguments, which this returns.
fn command(args: &[CString]) -> Option<(&str, &[CString])> {
    let mut args = args.get(1..)?;
    loop {
        let (flag, rest) = args.split_first()?;
        args = rest;
        match flag.to_str().ok()? {
            "-c" => {
                let (command, rest) = args.split_first()?;
                return Some((command.to_str().ok()?, rest));
            }
            "-X" => args = args.split_first()?.1,
            flag if is_flag(flag) => {}
            _ => return None,
        }
    }
}

fn is_flag(arg: &str) -> bool {
    if let Some(warning) = arg.strip_prefix("-W") {
        return !warning.is_empty();
    }
    arg.strip_prefix('-').is_some_and(|flags| {
        !flags.is_empty() && flags.chars().all(|flag| "BEIOPSbdqsv".contains(flag))
    })
}
