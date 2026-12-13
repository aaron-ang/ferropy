use anyhow::Context;
use ruff_db::system::SystemPathBuf;

fn main() -> anyhow::Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .context("Usage: ferropy <file.py>")?;
    let path = SystemPathBuf::from_path_buf(path.into())
        .map_err(|path| anyhow::anyhow!("Path is not valid UTF-8: {}", path.display()))?;

    for expression in ferropy::types_dump::dump_types(&path)? {
        println!(
            "{:<28} {:<40} {}",
            expression.source, expression.inferred_type, expression.rust_type
        );
    }

    Ok(())
}
