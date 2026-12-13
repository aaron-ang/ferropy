use anyhow::Context;
use ruff_db::system::SystemPathBuf;

fn main() -> anyhow::Result<()> {
    const USAGE: &str = "Usage: ferropy [--emit-rust] <file.py>";
    let mut args = std::env::args_os().skip(1);
    let first = args.next().context(USAGE)?;
    let emit = first == "--emit-rust";
    let path = if emit {
        args.next().context(USAGE)?
    } else {
        first
    };
    anyhow::ensure!(args.next().is_none(), USAGE);
    let path = SystemPathBuf::from_path_buf(path.into())
        .map_err(|path| anyhow::anyhow!("Path is not valid UTF-8: {}", path.display()))?;

    if emit {
        print!("{}", ferropy::codegen::emit_rust(&path)?);
        return Ok(());
    }

    for expression in ferropy::types_dump::dump_types(&path)? {
        println!(
            "{:<28} {:<40} {}",
            expression.source, expression.inferred_type, expression.rust_type
        );
    }

    Ok(())
}
