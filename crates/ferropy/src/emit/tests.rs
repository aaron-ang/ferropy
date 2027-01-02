//! Frontend-coupled codegen regression tests and ty gap pins.

use indoc::indoc;

use crate::hir::builtins::STR_METHODS as METHODS;
use crate::testing;

#[test]
fn every_method_has_exhaustive_cases() {
    let cases = include_str!("../../tests/fixtures/exhaustive/str_methods.py");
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
