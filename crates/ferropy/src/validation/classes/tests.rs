//! Pin the gaps in ty's analysis that this module covers. A test fails once ty
//! closes its gap, and its message names the code to change.

use indoc::indoc;

use crate::testing;

const VALUES: &str = "ty compares this value with the attribute of the base class. When every test \
                      with this message fails, delete `check_values`.";

const CALLABLES: &str = "ty compares methods that a decorator makes `Callable` values. When every \
                         test with this message fails, delete `retyped`.";

const DECORATORS: &str = indoc! {"
    from collections.abc import Callable

    def number(method: Callable[..., int]) -> Callable[[int], int]:
        return lambda value: value

    def text(method: Callable[..., int]) -> Callable[[str], str]:
        return lambda value: value

    class A:
        @number
        def convert(self) -> int:
            return 1

"};

#[test]
fn ty_accepts_a_value_of_another_type_than_the_base_class() {
    let reported = testing::diagnostics(indoc! {"
        class A:
            value = 1

        class B(A):
            value = 'a'
    "});
    assert_eq!(reported, [""; 0], "{VALUES}");
}

#[test]
fn ty_accepts_an_assignment_of_another_type_than_the_base_class() {
    let reported = testing::diagnostics(indoc! {"
        class A:
            def __init__(self) -> None:
                self.value = 1

        class B(A):
            def __init__(self) -> None:
                self.value = 'a'
    "});
    assert_eq!(reported, [""; 0], "{VALUES}");
}

#[test]
fn ty_accepts_a_callable_of_another_type_than_the_base_class() {
    let reported = testing::diagnostics(&format!(
        "{DECORATORS}{}",
        indoc! {"
            class B(A):
                @text
                def convert(self) -> int:
                    return 1
        "}
    ));
    assert_eq!(reported, [""; 0], "{CALLABLES}");
}

#[test]
fn ty_accepts_base_classes_with_callables_of_different_types() {
    let reported = testing::diagnostics(&format!(
        "{DECORATORS}{}",
        indoc! {"
            class B:
                @text
                def convert(self) -> int:
                    return 1

            class C(A, B): ...
        "}
    ));
    assert_eq!(reported, [""; 0], "{CALLABLES}");
}

#[test]
fn ty_accepts_an_object_of_the_defining_class_for_a_method_of_cls() {
    let reported = testing::diagnostics(indoc! {"
        class A:
            def show(self) -> None: ...

            @classmethod
            def run(cls, value: 'A') -> None:
                cls.show(value)
    "});
    assert_eq!(
        reported, [""; 0],
        "ty checks the object against the class that `cls` can be. Delete `check_receiver`."
    );
}
