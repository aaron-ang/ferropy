use std::{env, process::ExitCode};

use anyhow::{Context, Result, anyhow, bail};
use ruff_db::system::SystemPathBuf;
use ruff_python_ast::PythonVersion;

use ferropy::{
    codegen,
    diagnostics::{OutputFormat, Rejection},
    types_dump,
};

fn main() -> Result<ExitCode> {
    const USAGE: &str = "Usage: ferropy [--emit-rust] [--python-version X.Y] \
        [--output-format full|concise] <file.py>";
    let mut emit = false;
    let mut format = OutputFormat::Full;
    let mut python = None;
    let mut path = None;
    let mut args = env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--emit-rust" {
            emit = true;
        } else if arg == "--python-version" {
            let version = args.next().context(USAGE)?;
            let version = version.to_str().context(USAGE)?;
            python = Some(
                version
                    .parse::<PythonVersion>()
                    .map_err(|error| anyhow!("{error}"))?,
            );
        } else if arg == "--output-format" {
            format = match args.next().context(USAGE)?.to_str() {
                Some("full") => OutputFormat::Full,
                Some("concise") => OutputFormat::Concise,
                _ => bail!(USAGE),
            };
        } else if path.is_none() {
            path = Some(arg);
        } else {
            bail!(USAGE);
        }
    }
    let path = path.context(USAGE)?;
    let path = SystemPathBuf::from_path_buf(path.into())
        .map_err(|path| anyhow!("Path is not valid UTF-8: {}", path.display()))?;

    if emit {
        return match codegen::emit_rust(&path, python, format) {
            Ok(code) => {
                print!("{code}");
                Ok(ExitCode::SUCCESS)
            }
            Err(error) => match error.downcast::<Rejection>() {
                Ok(rejection) => {
                    eprint!("{rejection}");
                    Ok(ExitCode::FAILURE)
                }
                Err(error) => Err(error),
            },
        };
    }

    for expression in types_dump::dump_types(&path, python)? {
        println!(
            "{:<28} {:<40} {}",
            expression.source, expression.inferred_type, expression.rust_type
        );
    }

    Ok(ExitCode::SUCCESS)
}
