//! Repository tasks, run with `cargo xtask <task>`.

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
    /// Check every corpus program and report what the strict gate accepts
    Corpus(corpus::Args),
}

fn main() -> Result<()> {
    match Cli::parse().task {
        Task::Corpus(args) => corpus::run(&args),
    }
}
