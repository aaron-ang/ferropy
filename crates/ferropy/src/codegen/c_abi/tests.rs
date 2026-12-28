use anyhow::Result;
use indoc::indoc;
use ruff_db::system::SystemPath;

use crate::analysis::{self, Purpose};
use crate::diagnostics::OutputFormat;
use crate::program::Program;
use crate::testing;

fn emit(source: &str) -> Result<String> {
    let dir = tempfile::tempdir().unwrap();
    testing::write(dir.path(), &[("finance.py", source)]);
    let path = dir.path().join("finance.py");
    let path = SystemPath::from_std_path(&path).unwrap();
    let (db, file) = analysis::open(path, None, Purpose::Emit)?;
    let program = Program::load(&db, file, path, "finance", None);
    super::emit(
        &program,
        &db,
        SystemPath::new("finance.py"),
        OutputFormat::Concise,
    )
}

#[test]
fn accepts_scalar_functions_and_numeric_unions() {
    emit(indoc! {"
        from ferropy import export

        @export
        def calculate_tax(amount: float) -> float:
            return amount * 0.2

        @export
        def identity(value: float) -> float:
            return value

        @export
        def negate(value: bool) -> bool:
            return not value

        @export
        def integer_identity(value: int) -> int:
            return value

        def helper(value: int) -> int:
            return value
    "})
    .unwrap();
}

#[test]
fn reports_every_unsupported_boundary() {
    let error = emit(indoc! {"
        class Point:
            pass

        def unsupported(text: str, values: list[int], point: Point, optional: int | None) -> None:
            return None
    "})
    .unwrap_err();
    insta::assert_snapshot!(error.to_string(), @"
    finance.py:4:23: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float` or `int` is not supported
    finance.py:4:36: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float` or `int` is not supported
    finance.py:4:54: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float` or `int` is not supported
    finance.py:4:54: error[unsupported-type] an object in the signature of a library function is not supported yet
    finance.py:4:71: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float` or `int` is not supported
    finance.py:4:86: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float` or `int` is not supported
    finance.py:4:5: info[fallback] `unsupported` needs the interpreter: it has an error
    ");
}

#[test]
fn rejects_empty_and_nonportable_exports() {
    let empty = emit("pass\n").unwrap_err();
    insta::assert_snapshot!(empty.to_string(), @"finance.py:1:1: error[unsupported-syntax] a C ABI module without exported functions is not supported");
    let private = emit(indoc! {"
        from ferropy import export
        @export
        def _selected(value: bool) -> bool:
            return value
    "})
    .unwrap_err();
    insta::assert_snapshot!(private.to_string(), @"finance.py:3:5: error[unsupported-syntax] a C ABI export name that is not a portable C identifier is not supported");
}
