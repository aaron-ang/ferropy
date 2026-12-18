//! Recognize the command lines that `multiprocessing` starts its workers
//! with. `sys.executable` names the binary, so `CPython` runs each worker as
//! the binary with interpreter flags and `-c`. The binary acts as the
//! interpreter only for flags and a `-c` command that starts as one of
//! those does, and only when the binary that started it set the token, so a
//! program's own arguments always reach the program. Any other `-c` or `-m`
//! through `sys.executable` still runs the program, until mixed binaries.

use std::{
    env,
    ffi::CString,
    path::{Path, PathBuf},
};

/// The environment variable a binary sets to its own path for the processes
/// it starts. It stays out of the program's `os.environ`, but every process
/// the program starts inherits it, unlike under `CPython`.
pub(crate) const TOKEN: &str = "FERROPY_WORKER";

/// The absolute cache path a worker inherits alongside the token. The
/// program can change directory before it starts a worker.
pub(crate) const CACHE: &str = "FERROPY_WORKER_CACHE";

// The start of each command `multiprocessing` runs with `-c`: spawn, the
// forkserver before and since 3.13, and the resource tracker.
const COMMANDS: &[&str] = &[
    "from multiprocessing.spawn import spawn_main; spawn_main(",
    "from multiprocessing.forkserver import main; main(",
    "import sys; from multiprocessing.forkserver import main; main(",
    "from multiprocessing.resource_tracker import main;main(",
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

/// Return whether `args` is a worker's command line: the flags that
/// `subprocess._args_from_interpreter_flags` writes, then `-c` with one of
/// the commands, then any arguments.
fn is_command(args: &[CString]) -> bool {
    let mut args = args.iter().skip(1).map(|arg| arg.to_str().ok());
    loop {
        match args.next().flatten() {
            Some("-c") => {
                return args.next().flatten().is_some_and(|command| {
                    COMMANDS.iter().any(|start| command.starts_with(start))
                });
            }
            Some("-X") => {
                if args.next().flatten().is_none() {
                    return false;
                }
            }
            Some(flag) if is_flag(flag) => {}
            _ => return false,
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
