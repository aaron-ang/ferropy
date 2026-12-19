use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, ExitCode},
};

use anyhow::{Context, Result, anyhow};
use clap::{Args, Parser, Subcommand};
use ruff_db::system::{SystemPath, SystemPathBuf};
use ruff_python_ast::PythonVersion;
use ruff_python_stdlib::identifiers;

use ferropy::{
    Release,
    build::{self, Backend, Options, Profile, Program},
    codegen::Crate,
    diagnostics::{OutputFormat, Rejection},
    types_dump,
};

/// Compile typed Python programs into native binaries.
///
/// The generated Cargo package is kept in .ferropy/<name>/, next to a file or
/// inside a package directory. A file named like a command, such as build,
/// needs the explicit form: ferropy build build.
#[derive(Parser)]
#[command(
    version,
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Mode>,
    #[command(flatten)]
    build: BuildArgs,
}

#[derive(Subcommand)]
enum Mode {
    /// Check, emit and compile a native binary (the default)
    Build(BuildArgs),
    /// Report the strict gate's diagnostics and write the Cargo package without compiling it
    Check(CheckArgs),
    /// Build, then run the binary with the arguments after `--`
    Run(RunArgs),
}

#[derive(Args)]
struct Input {
    /// The Python program: a file, or a package directory with __main__.py
    // Optional to Rust so a command can stand in for the default build's file.
    #[arg(required = true)]
    file: Option<PathBuf>,
    /// Target this Python release, such as 3.13
    ///
    /// A `t` suffix, as in 3.14t, runs a program that falls back on the
    /// free-threaded build of `CPython`.
    #[arg(long, value_name = "X.Y[t]")]
    python_version: Option<Release>,
    /// How diagnostics are printed
    #[arg(long, value_enum, default_value_t = OutputFormat::Full)]
    output_format: OutputFormat,
}

#[derive(Args)]
struct BuildArgs {
    #[command(flatten)]
    input: Input,
    /// Write the binary to this path [default: ./<name>]
    #[arg(short, conflicts_with = "lib")]
    output: Option<PathBuf>,
    /// Build with Cargo's dev profile instead of release
    #[arg(long)]
    debug: bool,
    /// Build a Rust library crate in .ferropy/<name>.lib/ instead of a program
    ///
    /// A Cargo workspace that depends on the crate must list the .ferropy
    /// directory in workspace.exclude, because the crate is its own workspace.
    #[arg(long)]
    lib: bool,
    /// Run the program in an embedded `CPython` interpreter if the strict gate rejects it
    ///
    /// The binary still needs no Python installed. The first build for each
    /// Python release downloads a `CPython` build and links it once.
    #[arg(long, conflicts_with = "lib")]
    fallback: bool,
    /// Bundle this module in a fallback binary, with the modules it imports
    ///
    /// For modules the program imports in ways the build cannot follow,
    /// such as through `importlib.import_module` or `__import__`. Repeat the
    /// flag for each module.
    #[arg(long, value_name = "MODULE", value_parser = parse_module, requires = "fallback")]
    include: Vec<String>,
    /// How a program that falls back runs, for tests that compare the ways
    #[arg(long, value_enum, default_value_t = Backend::Auto, hide = true, requires = "fallback")]
    backend: Backend,
}

#[derive(Args)]
struct CheckArgs {
    #[command(flatten)]
    input: Input,
    /// Print every expression's type instead of checking
    #[arg(long)]
    dump_types: bool,
    /// Write a Rust library crate in .ferropy/<name>.lib/ instead of a program
    #[arg(long, conflicts_with = "dump_types")]
    lib: bool,
}

#[derive(Args)]
struct RunArgs {
    #[command(flatten)]
    input: Input,
    /// Build with Cargo's dev profile instead of release
    #[arg(long)]
    debug: bool,
    /// Run the program in an embedded `CPython` interpreter if the strict gate rejects it
    ///
    /// The binary still needs no Python installed. The first build for each
    /// Python release downloads a `CPython` build and links it once.
    #[arg(long)]
    fallback: bool,
    /// Bundle this module in a fallback binary, with the modules it imports
    ///
    /// For modules the program imports in ways the build cannot follow,
    /// such as through `importlib.import_module` or `__import__`. Repeat the
    /// flag for each module.
    #[arg(long, value_name = "MODULE", value_parser = parse_module, requires = "fallback")]
    include: Vec<String>,
    /// How a program that falls back runs, for tests that compare the ways
    #[arg(long, value_enum, default_value_t = Backend::Auto, hide = true, requires = "fallback")]
    backend: Backend,
    /// Arguments for the program
    #[arg(last = true)]
    args: Vec<OsString>,
}

fn kind(lib: bool) -> Crate {
    if lib { Crate::Library } else { Crate::Binary }
}

fn parse_module(value: &str) -> Result<String, String> {
    if value.split('.').all(identifiers::is_identifier) {
        Ok(value.to_owned())
    } else {
        Err("not a dotted module name".to_owned())
    }
}

impl Input {
    fn path(&self) -> Result<SystemPathBuf> {
        let file = self.file.clone().context("clap requires the file")?;
        SystemPathBuf::from_path_buf(file)
            .map_err(|path| anyhow!("Path is not valid UTF-8: {}", path.display()))
    }

    fn options(&self, debug: bool, fallback: bool, include: Vec<String>) -> Options {
        Options {
            fallback,
            include,
            python: self.python_version,
            format: self.output_format,
            backend: Backend::Auto,
            profile: if debug {
                Profile::Debug
            } else {
                Profile::Release
            },
        }
    }
}

fn main() -> Result<ExitCode> {
    let cli = Cli::parse();
    let result = match cli.command.unwrap_or(Mode::Build(cli.build)) {
        Mode::Check(args) => {
            let program = Program::resolve(&args.input.path()?, kind(args.lib))?;
            let options = args.input.options(false, false, Vec::new());
            if args.dump_types {
                dump_types(
                    program.entry(),
                    options.python.map(|release| release.version),
                )?;
                return Ok(ExitCode::SUCCESS);
            }
            build::emit(&program, &options).map(|()| None)
        }
        Mode::Build(args) if args.lib => {
            let program = Program::resolve(&args.input.path()?, Crate::Library)?;
            let options = args.input.options(args.debug, false, Vec::new());
            build::build(&program, None, &options).map(|package| {
                println!("{}", package.display());
                None
            })
        }
        Mode::Build(args) => {
            let program = Program::resolve(&args.input.path()?, Crate::Binary)?;
            let output = args.output.unwrap_or_else(|| executable(program.name()));
            build::build(
                &program,
                Some(&output),
                &Options {
                    backend: args.backend,
                    ..args.input.options(args.debug, args.fallback, args.include)
                },
            )
            .map(|_| None)
        }
        Mode::Run(args) => {
            let program = Program::resolve(&args.input.path()?, Crate::Binary)?;
            build::build(
                &program,
                None,
                &Options {
                    backend: args.backend,
                    ..args.input.options(args.debug, args.fallback, args.include)
                },
            )
            .map(|binary| Some((binary, args.args)))
        }
    };
    match result {
        Ok(Some((binary, args))) => run(&binary, &args),
        Ok(None) => Ok(ExitCode::SUCCESS),
        Err(error) => {
            let rejection = error.downcast::<Rejection>()?;
            eprint!("{rejection}");
            Ok(ExitCode::FAILURE)
        }
    }
}

fn dump_types(path: &SystemPath, python: Option<PythonVersion>) -> Result<()> {
    for expression in types_dump::dump_types(path, python)? {
        println!(
            "{:<28} {:<40} {}",
            expression.source, expression.inferred_type, expression.rust_type
        );
    }
    Ok(())
}

fn executable(name: &str) -> PathBuf {
    PathBuf::from(format!("{name}{}", env::consts::EXE_SUFFIX))
}

// Replace this process with the program, as `cargo run` does, so signals such
// as Ctrl-C and the exit status are the program's own.
#[cfg(unix)]
fn run(binary: &Path, args: &[OsString]) -> Result<ExitCode> {
    use std::os::unix::process::CommandExt as _;

    let error = Command::new(binary).args(args).exec();
    Err(error).with_context(|| format!("cannot run {}", binary.display()))
}

// Exit with the program's status, which on Windows can exceed a byte.
#[cfg(not(unix))]
fn run(binary: &Path, args: &[OsString]) -> Result<ExitCode> {
    use std::process;

    let status = Command::new(binary)
        .args(args)
        .status()
        .with_context(|| format!("cannot run {}", binary.display()))?;
    process::exit(status.code().unwrap_or(1))
}
