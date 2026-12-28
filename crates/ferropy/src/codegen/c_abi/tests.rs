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

#[test]
fn omitted_arguments_read_their_defaults_after_conversion() {
    let code = emit(indoc! {"
        from ferropy import export

        @export
        def label(text: str = \"hi\", count: int = 2) -> str:
            return text * count
    "})
    .unwrap();
    let wrapper = code.split_once("fn ferropy_finance_label(").unwrap().1;
    insta::assert_snapshot!(wrapper.split("\n    }\n").next().unwrap(), @r#"
            r#given_text: bool,
            r#text: *const ::std::ffi::c_char,
            r#text_length: usize,
            r#given_count: bool,
            r#count: i64,
            result: *mut AbiString,
            error: *mut AbiError,
        ) -> u32 {
            self::discard();
            unsafe {
                self::invoke(
                    result,
                    error,
                    || -> Result<String, Failure> {
                        let __value0 = if r#given_text {
                            Some(unsafe { self::text("text", r#text, r#text_length) }?)
                        } else {
                            None
                        };
                        super::r#label(
                                match __value0 {
                                    Some(present) => present,
                                    None => super::m0::default_0_0().map_err(Failure::Python)?,
                                },
                                if r#given_count {
                                    super::rt::PyNumber::Int(super::rt::PyInt::from(r#count))
                                } else {
                                    super::m0::default_0_1().map_err(Failure::Python)?
                                },
                            )
                            .map_err(Failure::Python)
                    },
                )
            }
    "#);
}

#[test]
fn rejects_redefined_function_with_other_defaults() {
    let error = emit(indoc! {"
        def name() -> str:
            return ''

        def total(first: str = name()) -> int:
            return 1

        def total(first: int | None = None, second: str | None = 'q') -> int:
            return 2
    "})
    .unwrap_err();
    insta::assert_snapshot!(error.to_string(), @"
    finance.py:7:5: error[unsupported-syntax] redefinition of function `total` is not supported
    finance.py:7:5: info[fallback] `total` needs the interpreter: it has an error
    ");
}
