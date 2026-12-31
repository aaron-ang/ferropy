//! Pin the gaps in ty's analysis that this module covers. A test fails once ty
//! closes its gap, and its message names the code to change.

use indoc::indoc;

use crate::testing;

#[test]
fn ty_accepts_a_wider_argument_than_the_self_of_an_override() {
    let reported = testing::diagnostics(indoc! {"
        from typing import Self

        class A:
            def same(self, other: Self) -> bool:
                return self is other

        class B(A):
            def same(self, other: Self) -> bool:
                return self is other

        def compare(left: A, right: A) -> bool:
            return left.same(right)

        compare(B(), A())
    "});
    assert_eq!(
        reported, [""; 0],
        "ty checks an argument against the `Self` of every override. Convert it in \
         `override_argument` without a check."
    );
}
