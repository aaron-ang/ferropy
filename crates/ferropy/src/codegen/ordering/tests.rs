//! Pin the gaps in ty's analysis that this module covers. A test fails once ty
//! closes its gap, and its message names the code to change.

use crate::testing;

#[test]
fn ty_ignores_the_parameter_of_an_ordering_method() {
    for ordering in [
        "sorted(items)",
        "items.sort()",
        "min(items)",
        "items < others",
        "reflected < swapped",
    ] {
        let source = format!(
            "class A:\n    def __lt__(self, other: int) -> bool:\n        return True\n\n\
             class B:\n    def __gt__(self, other: int) -> bool:\n        return True\n\n\
             def order(\n    items: list[A], others: list[A], reflected: list[B], swapped: list[B]\n\
             ) -> None:\n    {ordering}\n"
        );
        assert_eq!(
            testing::diagnostics(&source),
            [""; 0],
            "ty checks the values that `{ordering}` compares. When this fails for every operation, \
             delete `accept` and the checks that call it."
        );
    }
}
