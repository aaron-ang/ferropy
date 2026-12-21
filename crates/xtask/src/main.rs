//! Repository tasks, run with `cargo xtask <task>`.

mod codegen;
mod corpus;

use anyhow::Result;
use clap::{Parser, Subcommand};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    task: Task,
}

#[derive(Subcommand)]
enum Task {
    /// Refresh the standalone manifests embedded by the compiler
    Codegen(codegen::Args),
    /// Check and build every corpus program and report what the strict gate
    /// accepts and what the fallback builds
    Corpus(corpus::Args),
}

fn main() -> Result<()> {
    match Cli::parse().task {
        Task::Codegen(args) => codegen::run(&args),
        Task::Corpus(args) => corpus::run(&args),
    }
}
