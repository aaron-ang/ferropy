use indoc::indoc;
use ruff_db::system::SystemPathBuf;
use ruff_python_ast::PythonVersion;

use crate::testing;
use crate::types_dump::{self, ExpressionType};

fn find<'a>(found: &'a [ExpressionType], source: &str) -> &'a ExpressionType {
    found
        .iter()
        .find(|expression| expression.source == source)
        .unwrap_or_else(|| panic!("no expression `{source}` in {found:#?}"))
}

#[test]
fn recursive_call_maps_to_pyint() {
    let found =
        types_dump::dump_types(&testing::fixture("fib.py"), Some(PythonVersion::PY312)).unwrap();

    assert_eq!(find(&found, "fib(i - 1) + fib(i - 2)").rust_type, "PyInt");
    assert_eq!(find(&found, "i == 0 or i == 1").rust_type, "bool");
}

#[test]
fn annotated_float_preserves_numeric_kind() {
    let found =
        types_dump::dump_types(&testing::fixture("mixed.py"), Some(PythonVersion::PY312)).unwrap();

    assert_eq!(
        find(&found, "subtotal * (1 + tax_rate)").inferred_type,
        "float"
    );
    assert_eq!(
        find(&found, "subtotal * (1 + tax_rate)").rust_type,
        "PyNumber"
    );
}

#[test]
fn untyped_and_any_values_are_rejected() {
    let found =
        types_dump::dump_types(&testing::fixture("mixed.py"), Some(PythonVersion::PY312)).unwrap();

    assert_eq!(find(&found, "x + 1").rust_type, "Err(Dynamic)");
    assert_eq!(find(&found, "json.loads(\"{}\")").rust_type, "Err(Dynamic)");
}

#[test]
fn relative_path_matches_absolute_path() {
    let relative = SystemPathBuf::from("tests/fixtures/fib.py");
    assert_eq!(
        types_dump::dump_types(&relative, Some(PythonVersion::PY312)).unwrap(),
        types_dump::dump_types(&testing::fixture("fib.py"), Some(PythonVersion::PY312)).unwrap()
    );
}

#[test]
fn dynamic_union_is_rejected() {
    let found = types_dump::dump_types(
        &testing::fixture("dynamic_union.py"),
        Some(PythonVersion::PY312),
    )
    .unwrap();
    assert_eq!(find(&found, "value").rust_type, "Err(Dynamic)");
}

#[test]
fn concrete_and_annotated_numbers() {
    let found = types_dump::dump_types(&testing::fixture("numbers.py"), Some(PythonVersion::PY312))
        .unwrap();
    for (expr, ty) in [
        ("2j", "Complex64"),
        ("3.5", "f64"),
        ("identity(2)", "PyNumber"),
        ("2", "PyInt"),
    ] {
        assert_eq!(find(&found, expr).rust_type, ty);
    }
}

#[test]
fn containers_map_by_kind() {
    let found = types_dump::dump_types(
        &testing::fixture("containers.py"),
        Some(PythonVersion::PY312),
    )
    .unwrap();
    for (expr, ty) in [
        ("xs", "PyList"),
        ("d", "PyDict"),
        ("t", "PyTuple"),
        ("s", "String"),
        ("print(xs, d, t, s)", "()"),
    ] {
        assert_eq!(find(&found, expr).rust_type, ty, "{expr}");
    }
}

#[test]
fn unreachable_code_is_never_bool() {
    let found = types_dump::dump_types(
        &testing::fixture("unreachable.py"),
        Some(PythonVersion::PY312),
    )
    .unwrap();
    assert_eq!(find(&found, "x + 1").rust_type, "Err(NotMapped(\"Never\"))");
}

#[test]
fn unions_join_their_members() {
    let found =
        types_dump::dump_types(&testing::fixture("unions.py"), Some(PythonVersion::PY312)).unwrap();
    for (expr, ty) in [
        ("find([1, 2], 2)", "Option<PyInt>"),
        ("r + 1", "PyInt"),
        ("mixed(True)", "Value"),
    ] {
        assert_eq!(find(&found, expr).rust_type, ty, "{expr}");
    }
}

#[test]
fn objects_map_to_their_class() {
    let directory = tempfile::tempdir().unwrap();
    let source = indoc! {"
        from typing import Self

        from shapes import Shape


        class Node:
            def me(self) -> Self:
                return self


        Node().me()
        Shape()
    "};
    let modules = [
        ("input.py", source),
        ("shapes.py", "class Shape:\n    pass\n"),
    ];
    testing::write(directory.path(), &modules);
    let path = SystemPathBuf::from_path_buf(directory.path().join("input.py")).unwrap();
    let found = types_dump::dump_types(&path, Some(PythonVersion::PY312)).unwrap();
    for (expr, ty) in [
        ("self", "Node"),
        ("Node().me()", "Node"),
        ("Shape()", "Shape"),
    ] {
        assert_eq!(find(&found, expr).rust_type, ty, "{expr}");
    }
}
