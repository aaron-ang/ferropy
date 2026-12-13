mod common;

use ruff_db::system::SystemPathBuf;

use ferropy::types_dump::{self, ExpressionType};

fn find<'a>(found: &'a [ExpressionType], source: &str) -> &'a ExpressionType {
    found
        .iter()
        .find(|expression| expression.source == source)
        .unwrap_or_else(|| panic!("no expression `{source}` in {found:#?}"))
}

#[test]
fn recursive_call_maps_to_i64() {
    let found = types_dump::dump_types(&common::fixture("fib.py")).unwrap();

    assert_eq!(find(&found, "fib(i - 1) + fib(i - 2)").rust_type, "i64");
    assert_eq!(find(&found, "i == 0 or i == 1").rust_type, "bool");
}

#[test]
fn annotated_float_maps_to_f64() {
    let found = types_dump::dump_types(&common::fixture("mixed.py")).unwrap();

    assert_eq!(
        find(&found, "subtotal * (1 + tax_rate)").inferred_type,
        "float"
    );
    assert_eq!(find(&found, "subtotal * (1 + tax_rate)").rust_type, "f64");
}

#[test]
fn untyped_and_any_values_are_rejected() {
    let found = types_dump::dump_types(&common::fixture("mixed.py")).unwrap();

    assert_eq!(find(&found, "x + 1").rust_type, "Err(Dynamic)");
    assert_eq!(find(&found, "json.loads(\"{}\")").rust_type, "Err(Dynamic)");
}

#[test]
fn relative_path_matches_absolute_path() {
    let relative = SystemPathBuf::from("tests/fixtures/fib.py");
    assert_eq!(
        types_dump::dump_types(&relative).unwrap(),
        types_dump::dump_types(&common::fixture("fib.py")).unwrap()
    );
}

#[test]
fn dynamic_union_is_rejected() {
    let found = types_dump::dump_types(&common::fixture("dynamic_union.py")).unwrap();
    assert_eq!(find(&found, "value").rust_type, "Err(Dynamic)");
}
