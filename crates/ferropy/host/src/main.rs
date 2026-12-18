//! The host for programs without native code, which runs them in the
//! embedded `CPython` interpreter.

use std::process::ExitCode;

fn main() -> ExitCode {
    ferropy_host::main(&[])
}
