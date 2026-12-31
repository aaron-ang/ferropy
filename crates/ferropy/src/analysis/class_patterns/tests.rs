//! Pin the gaps in ty's analysis that this module covers. A test fails once ty
//! closes its gap, and its message names the code to change.

use indoc::indoc;

use crate::testing;

const CLOSED: &str = "ty does not take a class pattern to match an object that can lack the \
                      attribute. When every test with this message fails, delete `unproven` and \
                      `Validator::covering_pattern`.";

// The type of the subject after a pattern reads it and returns, where the class `Box`
// has `body`.
fn after_pattern(body: &str) -> String {
    let source = format!(
        "class Box:\n    {body}\n\n\
         def show(box: Box) -> Box:\n    match box:\n        case Box(size=_):\n            \
         return box\n    return box\n"
    );
    testing::last_value(&source)
}

#[test]
fn ty_takes_a_declared_attribute_for_set() {
    assert_eq!(after_pattern("size: int"), "Never", "{CLOSED}");
}

#[test]
fn ty_ignores_an_attribute_error_from_a_property() {
    let body = indoc! {"
        @property
            def size(self) -> int:
                raise AttributeError"};
    assert_eq!(after_pattern(body), "Never", "{CLOSED}");
}
