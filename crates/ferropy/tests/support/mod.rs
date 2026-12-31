//! Shared integration helpers, re-exported below. See CONTRIBUTING.md for placement rules.

// Each binary uses only some of the helpers.
#![allow(dead_code)]

mod c;
mod cli;
mod cpython;
mod dirs;
mod process;
mod program;
mod release;
mod unordered;

#[cfg(windows)]
#[allow(unused_imports)]
pub use process::detached_status;

// The index. A binary that uses none of a module's helpers would otherwise
// warn about its re-export.
#[allow(unused_imports)]
pub use self::{
    c::{check_cpp_header, compile_c_client},
    cli::{errors, ferropy, generated_rust, lock, rejection},
    cpython::cpython,
    dirs::{cache, target, tempdir, test_dir},
    process::{
        Invocation, Outcome, close_stdout_after_line, closed_stdout, combined_output, exe,
        first_differences, run_with, run_within, stdout, text_mode, write_once_ready,
    },
    program::{Program, fixture},
    release::{RELEASES, SNAPSHOT_RELEASE},
    unordered::{has_set, unordered},
};
#[allow(unused_imports)]
pub(crate) use release::{configured_python_releases, per_release};
