use std::env;

use anyhow::{Context, Result, anyhow, ensure};
use ruff_db::system::SystemPathBuf;

use ferropy::{codegen, types_dump};

fn main() -> Result<()> {
    const USAGE: &str = "Usage: ferropy [--emit-rust] <file.py>";
    let mut args = env::args_os().skip(1);
    let first = args.next().context(USAGE)?;
    let emit = first == "--emit-rust";
    let path = if emit {
        args.next().context(USAGE)?
    } else {
        first
    };
    ensure!(args.next().is_none(), USAGE);
    let path = SystemPathBuf::from_path_buf(path.into())
        .map_err(|path| anyhow!("Path is not valid UTF-8: {}", path.display()))?;

    if emit {
        print!("{}", codegen::emit_rust(&path)?);
        return Ok(());
    }

    for expression in types_dump::dump_types(&path)? {
        println!(
            "{:<28} {:<40} {}",
            expression.source, expression.inferred_type, expression.rust_type
        );
    }

    Ok(())
}
