//! Measure ty inference, strict checks, and emission with a fresh database.
//! Keep the program list aligned with the `programs` example.

use std::path::Path;

use ruff_db::system::SystemPath;
use ruff_python_ast::PythonVersion;

use ferropy::codegen;
use ferropy::diagnostics::OutputFormat;

fn main() {
    divan::main();
}

#[divan::bench(args = ["numeric", "calls", "strings", "containers", "arguments", "globals", "locals"])]
fn emit(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("programs")
        .join(format!("{name}.py"));
    let path = SystemPath::from_std_path(&path).unwrap();
    codegen::emit_rust(
        path,
        Some(PythonVersion::PY312.into()),
        OutputFormat::Concise,
        codegen::Crate::Binary,
    )
    .unwrap()
}
