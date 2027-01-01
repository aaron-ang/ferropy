use crate::hir::builtins::STR_METHODS as METHODS;

#[test]
fn every_method_has_exhaustive_cases() {
    let cases = include_str!("../../../tests/fixtures/exhaustive/str_methods.py");
    let missing = METHODS
        .iter()
        .filter(|name| !cases.contains(&format!(".{name}(")))
        .collect::<Vec<_>>();
    assert!(
        missing.is_empty(),
        "call these `str` methods in tests/fixtures/exhaustive/str_methods.py on every \
         short string and with edge arguments, to compare them with CPython: {missing:?}"
    );
}
