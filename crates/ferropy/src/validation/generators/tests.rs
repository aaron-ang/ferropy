//! Pin the gaps in ty's analysis that this module covers. A test fails once ty
//! closes its gap, and its message names the code to change.

use indoc::indoc;

use crate::testing;

#[test]
fn ty_types_a_generator_expression_by_the_values_at_its_creation() {
    let read = testing::last_read(
        indoc! {"
            def run() -> None:
                value: int | str = 1
                values = (value for _ in range(1))
                value = 'a'
                print(list(values))
        "},
        "value",
    );
    assert!(
        !read.contains("str") && !read.contains("\"a\""),
        "ty types this read with every value of the variable. Delete `check_shared` and \
         `reject_shared`. ty gives the read the type {read}."
    );
}
