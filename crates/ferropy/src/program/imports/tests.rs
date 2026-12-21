use super::*;

#[test]
fn skips_type_checking_and_marks_imports_in_functions() {
    let code = "class C:\n    def f(self):\n        import a\n\
                    if typing.TYPE_CHECKING:\n    import b\nelse:\n    import c\n\
                    if TYPE_CHECKING:\n    import d\n";
    let parsed = ruff_python_parser::parse_module(code).unwrap();
    let names: Vec<_> = runtime_imports(parsed.suite())
        .into_iter()
        .filter_map(|(stmt, deferred)| {
            Some((stmt.as_import_stmt()?.names[0].name.to_string(), deferred))
        })
        .collect();
    assert_eq!(names, [("a".to_owned(), true), ("c".to_owned(), false)]);
}
