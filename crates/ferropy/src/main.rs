use std::env;

use anyhow::{Context, Result, anyhow, bail};
use ruff_db::system::SystemPathBuf;
use ruff_python_ast::PythonVersion;

use ferropy::{codegen, types_dump};

fn main() -> Result<()> {
    const USAGE: &str = "Usage: ferropy [--emit-rust] [--python-version X.Y] <file.py>";
    let mut emit = false;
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
        print!("{}", codegen::emit_rust(&path, python)?);
        return Ok(());
    }

    for expression in types_dump::dump_types(&path, python)? {
        println!(
            "{:<28} {:<40} {}",
            expression.source, expression.inferred_type, expression.rust_type
        );
    }

    Ok(())
}
