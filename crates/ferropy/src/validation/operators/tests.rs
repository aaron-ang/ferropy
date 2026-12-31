//! Pin the gaps in ty's analysis that this module covers. A test fails once ty
//! closes its gap, and its message names the code to change.

use indoc::indoc;

use crate::testing;

#[test]
fn ty_ignores_the_reflected_method_that_extends_a_list() {
    for (operator, method) in [("+=", "__radd__"), ("*=", "__rmul__")] {
        let source = format!(
            "from collections.abc import Iterator\n\n\
             class Bag:\n    \
             def __iter__(self) -> Iterator[int]:\n        return iter([1])\n    \
             def __index__(self) -> int:\n        return 2\n    \
             def {method}(self, other: list[int]) -> str:\n        return 'bag'\n\n\
             def update(items: list[int], bag: Bag) -> object:\n    \
             items {operator} bag\n    return items\n"
        );
        assert_eq!(
            testing::last_value(&source),
            "list[int]",
            "ty finds the `{method}` that Python tries before `{operator}` extends a list. When \
             this fails for both operators, delete the check of `list_error` on what a known \
             method returns, but keep its checks on what a method accepts and on iterables that \
             can hide a method."
        );
    }
}

#[test]
fn ty_passes_over_a_method_that_does_not_take_the_operand() {
    let value = testing::last_value(indoc! {"
        class Left:
            def __add__(self, other: int) -> int:
                return 1

        class Right:
            def __radd__(self, other: Left) -> str:
                return 'right'

        def add(left: Left, right: Right) -> object:
            return left + right
    "});
    assert_eq!(
        value, "str",
        "ty checks every method that a binary operator calls. Use the attempts of the operation \
         for it in `checked_methods`, which must still find the methods of the other operators."
    );
}
