#[path = "../host/src/cache.rs"]
mod cache;
mod clean;
mod run;

use std::{env, ffi::OsString, path::PathBuf, process::ExitCode};

use anyhow::{Context, Result, anyhow};
use clap::{ArgGroup, Args, Parser, Subcommand};
use ruff_db::system::{SystemPath, SystemPathBuf};
use ruff_python_ast::PythonVersion;
use ruff_python_stdlib::identifiers;

use ferropy::{
    Release,
    build::{self, Backend, DataInclude, Options, Profile, Program, Target},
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
    /// Remove unused unpacked programs, standard libraries and temporary executables from the cache
    Clean,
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
#[command(group(
    ArgGroup::new("library_options")
        .args(["lib", "python", "c_abi"])
        .multiple(true)
        .conflicts_with_all(["add_data", "data_from_wheel", "backend"])
))]
struct BuildArgs {
    #[command(flatten)]
    input: Input,
    /// Write the binary to this path [default: ./<name>]
    #[arg(short, conflicts_with = "lib")]
    output: Option<PathBuf>,
    /// Build with Cargo's dev profile instead of release
    #[arg(long)]
    debug: bool,
    #[command(flatten)]
    artifact: ArtifactArgs,
    #[command(flatten)]
    execution: Execution,
}

#[derive(Args)]
#[group(id = "artifact", multiple = false, conflicts_with = "include")]
struct ArtifactArgs {
    /// Generate a Rust library crate in .ferropy/<name>.lib/ instead of a program
    ///
    /// A Cargo workspace that depends on the crate must list the .ferropy
    /// directory in workspace.exclude, because the crate is its own workspace.
    /// Library builds always use strict mode.
    #[arg(long)]
    lib: bool,
    /// Generate an extension imported by the target `CPython` interpreter
    #[arg(long)]
    python: bool,
    /// Generate a standalone C ABI shared library and C header from exported functions
    #[arg(long)]
    c_abi: bool,
}

#[derive(Args)]
struct Includes {
    /// Bundle this module in a fallback binary, with the modules it imports
    ///
    /// For modules the program imports in ways the build cannot follow,
    /// such as through `importlib.import_module` or a computed name that
    /// `__import__` takes. Repeat the flag for each module. `check` reports
    /// on the modules that a build with the same flags covers.
    #[arg(long, value_name = "MODULE", value_parser = parse_module)]
    include: Vec<String>,
}

#[derive(Args)]
struct Execution {
    /// Fail if the program cannot compile entirely to Rust
    ///
    /// By default, the first build that needs `CPython` downloads it for the
    /// target release and embeds it in the binary.
    #[arg(long, conflicts_with = "include")]
    strict: bool,
    #[command(flatten)]
    includes: Includes,
    /// Bundle a file or directory's contents in this relative directory
    ///
    /// SOURCE is relative to the current directory; DEST is relative to the
    /// entry module. The last `=` separates them. Repeat for extra assets.
    /// Parent destinations preserve reads through __file__ without leaving
    /// the extracted program.
    #[arg(long, value_name = "SOURCE=DEST", conflicts_with = "strict")]
    add_data: Vec<DataInclude>,
    /// Bundle non-Python package resources selected by an existing wheel
    ///
    /// Uses the wheel's RECORD instead of interpreting backend include/exclude
    /// settings. Build the wheel separately. This does not install Python code
    /// or compiled extension modules, or resolve dependencies. Repeat for each
    /// wheel.
    #[arg(long, value_name = "WHEEL", conflicts_with = "strict")]
    data_from_wheel: Vec<PathBuf>,
    /// How a program that falls back runs, for tests that compare the ways
    #[arg(long, value_enum, default_value_t = Backend::Auto, hide = true, conflicts_with = "strict")]
    backend: Backend,
}

#[derive(Args)]
struct CheckArgs {
    #[command(flatten)]
    input: Input,
    /// Print every expression's type instead of checking
    #[arg(long, conflicts_with_all = ["artifact", "include"])]
    dump_types: bool,
    #[command(flatten)]
    includes: Includes,
    #[command(flatten)]
    artifact: ArtifactArgs,
}

#[derive(Args)]
struct RunArgs {
    #[command(flatten)]
    input: Input,
    /// Build with Cargo's dev profile instead of release
    #[arg(long)]
    debug: bool,
    #[command(flatten)]
    execution: Execution,
    /// Arguments for the program
    #[arg(last = true)]
    args: Vec<OsString>,
}

impl ArtifactArgs {
    fn target(&self) -> Target {
        if self.lib {
            Target::RustLibrary
        } else if self.python {
            Target::PythonExtension
        } else if self.c_abi {
            Target::CAbi
        } else {
            Target::Binary
        }
    }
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

    fn options(&self, debug: bool) -> Options {
        Options {
            python: self.python_version,
            format: self.output_format,
            profile: if debug {
                Profile::Debug
            } else {
                Profile::Release
            },
            ..Options::default()
        }
    }
}

impl Execution {
    fn options(self, input: &Input, debug: bool) -> Options {
        Options {
            strict: self.strict,
            include: self.includes.include,
            data: self.add_data,
            data_wheels: self.data_from_wheel,
            backend: self.backend,
            ..input.options(debug)
        }
    }
}

fn main() -> Result<ExitCode> {
    let cli = Cli::parse();
    let result = match cli.command.unwrap_or(Mode::Build(cli.build)) {
        Mode::Clean => {
            clean::run()?;
            return Ok(ExitCode::SUCCESS);
        }
        Mode::Check(args) => {
            let program = Program::resolve(&args.input.path()?, args.artifact.target())?;
            let options = Options {
                include: args.includes.include,
                ..args.input.options(false)
            };
            if args.dump_types {
                dump_types(
                    program.entry(),
                    options.python.map(|release| release.version),
                )?;
                return Ok(ExitCode::SUCCESS);
            }
            build::emit(&program, &options).map(|()| None)
        }
        Mode::Build(args) if args.artifact.lib => {
            let program = Program::resolve(&args.input.path()?, Target::RustLibrary)?;
            let options = args.input.options(args.debug);
            build::build(&program, None, &options).map(|package| {
                println!("{}", package.path().display());
                None
            })
        }
        Mode::Build(args) if args.artifact.python => {
            let program = Program::resolve(&args.input.path()?, Target::PythonExtension)?;
            build::build(
                &program,
                args.output.as_deref(),
                &args.input.options(args.debug),
            )
            .map(|extension| {
                println!("{}", extension.path().display());
                None
            })
        }
        Mode::Build(args) if args.artifact.c_abi => {
            let program = Program::resolve(&args.input.path()?, Target::CAbi)?;
            build::build(
                &program,
                args.output.as_deref(),
                &args.input.options(args.debug),
            )
            .map(|_| None)
        }
        Mode::Build(args) => {
            let program = Program::resolve(&args.input.path()?, Target::Binary)?;
            let output = args.output.unwrap_or_else(|| executable(program.name()));
            build::build(
                &program,
                Some(&output),
                &args.execution.options(&args.input, args.debug),
            )
            .map(|_| None)
        }
        Mode::Run(args) => {
            let program = Program::resolve(&args.input.path()?, Target::Binary)?;
            build::build(
                &program,
                None,
                &args.execution.options(&args.input, args.debug),
            )
            .map(|binary| Some((binary, args.args)))
        }
    };
    match result {
        Ok(Some((binary, args))) => run::run(binary, &args),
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
