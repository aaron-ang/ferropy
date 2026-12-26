use indoc::indoc;

use super::*;
use crate::testing;

#[test]
fn skips_dead_code_and_marks_imports_in_functions() {
    let code = indoc! {"
        import typing

        class C:
            def f(self):
                import a

        if typing.TYPE_CHECKING:
            import b
        else:
            import c
        if other.TYPE_CHECKING:
            import d
    "};
    let names = testing::with_model(&[("input.py", code)], |model, body| {
        runtime_imports(body, &Dead::in_module(model, body))
            .into_iter()
            .map(|(stmt, deferred)| {
                let import = stmt.as_import_stmt().unwrap();
                (import.names[0].name.to_string(), deferred)
            })
            .collect::<Vec<_>>()
    });
    let expected = [("typing", false), ("a", true), ("c", false), ("d", false)];
    assert_eq!(
        names,
        expected.map(|(name, deferred)| (name.to_owned(), deferred))
    );
}
