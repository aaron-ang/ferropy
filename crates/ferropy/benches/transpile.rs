//! The time ferropy takes to check a program and emit its Rust, for each
//! program that the `programs` benchmark runs. Add new programs to both.
//!
//! Each run opens a fresh database, so it measures the whole pipeline: ty's
//! inference, the strict gate and the emitter.

use std::path::Path;

use ruff_db::system::SystemPath;
use ruff_python_ast::PythonVersion;

use ferropy::codegen;
use ferropy::diagnostics::OutputFormat;

fn main() {
    divan::main();
}

#[divan::bench(args = ["numeric", "strings", "containers", "globals", "locals"])]
fn emit(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("benches/programs")
        .join(format!("{name}.py"));
    let path = SystemPath::from_std_path(&path).unwrap();
    codegen::emit_rust(
        path,
        Some(PythonVersion::PY312),
        OutputFormat::Concise,
        codegen::Crate::Binary,
    )
    .unwrap()
}
