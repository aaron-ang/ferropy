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

        def unsupported(values: list[int], mapping: dict[str, int], pair: tuple,
                        data: bytes, optional: int | str, text: int | float | None,
                        point: Point) -> None:
            return None
    "})
    .unwrap_err();
    insta::assert_snapshot!(error.to_string(), @"
    finance.py:4:25: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:4:45: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:4:67: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:5:23: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:5:40: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:5:57: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:6:24: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:6:24: error[unsupported-type] an object in the signature of a library function is not supported yet
    finance.py:6:34: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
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

#[test]
fn take_string_clashes_only_with_a_str_result() {
    let error = emit(indoc! {"
        from ferropy import export

        @export
        def take_string(value: int) -> int:
            return value

        @export
        def text(value: list[int]) -> str:
            return 'x'
    "})
    .unwrap_err();
    insta::assert_snapshot!(error.to_string(), @"
    finance.py:4:5: error[unsupported-syntax] a C ABI export named `take_string` in a module that exports a `str` result is not supported
    finance.py:8:17: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    ");
    emit(indoc! {"
        from ferropy import export

        @export
        def take_string(value: int) -> int:
            return value
    "})
    .unwrap();
}

#[test]
fn rejects_other_optional_spellings() {
    let error = emit(indoc! {"
        from typing import Optional, Union

        Count = int | None

        def f(a: list[int] | None, b: Optional[Optional[int]], c: 'int | None', d: Count,
              e: Union[int, str, None], f: Optional[list[int]]) -> 'str | None':
            return None
    "})
    .unwrap_err();
    insta::assert_snapshot!(error.to_string(), @"
    finance.py:5:10: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:5:31: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:5:59: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:5:76: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:6:10: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:6:36: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    finance.py:6:60: error[unsupported-syntax] a C ABI signature with annotations other than builtin `bool`, `float`, `int` or `str`, or one of them with `None` is not supported
    ");
}
