//! Helpers that the integration test binaries share. Each binary declares
//! `mod support;` and calls them as `support::name`.
//!
//! Put a helper here when a second binary needs it, or when it runs the
//! CLI or another process as the helpers here do. A helper that one
//! binary needs for its own area stays in that binary's files, and a helper
//! that one test needs stays beside that test. Re-export every helper below,
//! so this list is the index of what exists.

// Each binary uses only some of the helpers.
#![allow(dead_code)]

mod cli;
mod cpython;
mod dirs;
mod process;
mod program;
mod release;

// The index. A binary that uses none of a module's helpers would otherwise
// warn about its re-export.
#[allow(unused_imports)]
pub use self::{
    cli::{errors, ferropy, generated_rust, lock, rejection},
    cpython::cpython,
    dirs::{cache, target, tempdir, test_dir},
    process::{Outcome, exe, run_within, stdout, text_mode},
    program::{Program, fixture},
    release::{RELEASES, SNAPSHOT_RELEASE},
};
#[allow(unused_imports)]
pub(crate) use release::per_release;
