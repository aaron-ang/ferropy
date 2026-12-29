use indoc::indoc;

use crate::differential;

#[test]
fn classes_read_as_values() {
    differential::compare(indoc! {r#"
        class A:
            kind = "a"

            def __init__(self, n: int) -> None:
                self.n = n

            @classmethod
            def own(cls) -> "type[A]":
                return cls


        class B(A):
            kind = "b"


        class C:
            pass


        LIMIT: type[A] = A
        holder = [A, B]
        table = {"a": A, "c": C}
        keys = {int: 1, str: 2}
        pair = (A, C)


        class Node:
            cls_ref: type[A] = A

            def __init__(self, c: type[A] = A) -> None:
                self.c = c


        def pick(flag: bool) -> type[A]:
            return B if flag else A


        def make(c: type[A] | None = None) -> type[A] | None:
            return c


        def deco(c: type[A]) -> type[A]:
            def inner() -> type[A]:
                return c
            return inner()


        def first(c: type[A] | None) -> str:
            if c is None:
                return "none"
            return "some"


        for k in (A, B):
            print(k == A)
        first_item = holder[0]
        print(first_item == A, keys[int], pair[1] == C)
        print(Node().c == A, Node.cls_ref == A, LIMIT == A)
        print(A.own() == A, B.own() == B, pick(True) == B, deco(B) == B)
        print(make() is None, first(None), first(A), int == int)
        print(str(A.own()) == str(A))
    "#});
}

#[test]
fn rejects_calls_of_classes_that_variables_hold() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class Point:
            def tag(self) -> str:
                return "p"


        class Sub(Point):
            def tag(self) -> str:
                return "s"


        def make(cls: type[Point]) -> Point:
            return cls()


        print(make(Sub).tag())
    "#}), @"input.py:12:12: error[unsupported-syntax] calling `cls`, a class held in a variable is not supported yet");
}

#[test]
fn narrowed_optional_classes_keep_their_class() {
    differential::compare(indoc! {"
        class A:
            pass


        def show(c: type[A] | None) -> None:
            if c:
                print(c)
            if c is not None:
                print(c)


        show(A)
        show(None)
    "});
}

#[test]
fn classes_passed_to_exception_and_object_parameters() {
    differential::compare(indoc! {"
        def show(e: type[ValueError], o: object) -> None:
            print(e, o)


        show(ValueError, object)
        show(UnicodeError, int)
    "});
}

#[test]
fn rejects_exception_classes_that_the_runtime_lacks() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(KeyboardInterrupt, ValueError)
    "}), @"input.py:1:7: error[unsupported-syntax] matching an exception with `KeyboardInterrupt` is not supported");
}

#[test]
fn rejects_subscripted_classes_as_values() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(list[int])
    "}), @"input.py:1:7: error[unsupported-type] `list[int]` is an alias object of a class, which is not a value yet");
}

#[test]
fn rejects_classes_where_a_callable_is_expected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        def make() -> Callable[[str], int]:
            return int


        print(make() is None)
    "}), @"input.py:5:12: error[unsupported-operation] a class where a `Callable` is expected is not supported");
}

#[test]
fn rejects_calls_of_classes_that_containers_and_attributes_hold() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class A:
            def __init__(self, n: int) -> None:
                self.n = n


        class Holder:
            c: type[A] = A

            def go(self) -> A:
                return self.c(1)


        cs = [A]
        print(cs[0](2).n, Holder().go().n)
    "}), @"
    input.py:10:16: error[unsupported-syntax] calling a class held in a container, an attribute or a call result is not supported yet
    input.py:14:7: error[unsupported-syntax] calling a class held in a container, an attribute or a call result is not supported yet
    ");
}

#[test]
fn class_methods_use_cls_in_comprehensions_lambdas_and_reassignments() {
    differential::compare(indoc! {r#"
        class A:
            @classmethod
            def gen(cls) -> int:
                return sum(1 for _ in (cls for _ in range(3)))

            @classmethod
            def filtered(cls) -> int:
                return len([x for x in range(3) if cls])

            @classmethod
            def lam(cls) -> int:
                f = lambda: 3
                return f()

            @classmethod
            def reassign(cls, other: "A") -> int:
                cls = other
                return 1


        print(A.gen(), A.filtered(), A.lam(), A.reassign(A()))
    "#});
}

#[test]
fn type_and_the_name_of_a_class() {
    differential::compare(indoc! {r#"
        class A:
            pass


        class B(A):
            pass


        def make() -> A:
            print("made")
            return A()


        def kind(x: A) -> str:
            return type(x).__name__


        def held(c: type[A]) -> str:
            return c.__name__


        print(kind(B()), type(A()).__name__, A.__name__, held(B))
        print(type(make()).__name__, type(3).__name__, type("s").__name__)
        print(type(None).__name__, type([1]).__name__, type(1.5).__name__)
    "#});
}

#[test]
fn rejects_type_of_functions_and_three_argument_type() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def f(x: int) -> int:
            return x


        print(type(f).__name__)
        print(type("A", (), {}).__name__)
    "#}), @r#"
    input.py:5:7: error[unsupported-type] `type(f)` has type <class 'FunctionType'>
    input.py:5:7: error[unsupported-syntax] attribute access is not supported yet
    input.py:6:7: error[unsupported-type] `type("A", (), {})` has type <class 'A'>
    input.py:6:7: error[unsupported-syntax] attribute access is not supported yet
    "#);
}

#[test]
fn identity_tests_compare_classes() {
    differential::compare(indoc! {r#"
        class A:
            pass


        class B(A):
            pass


        def same(d: type[A], e: type[A] | None) -> str:
            if e is None:
                return "none"
            return str(d is A) + str(e is d) + str(d is not B) + str(A is None)


        def pick(flag: bool) -> type[A] | None:
            return A if flag else None


        def mixed(x: object, c: type[A]) -> bool:
            return x is c


        print(same(A, B), same(B, None), same(A, A))
        print(pick(True) is A, pick(False) is None, B is not A, A is A)
        print(type(A()) is A, type(B()) is A, type(A()) is not B)
        print(mixed(A(), A), mixed(A, A))
        values = [A, B, None]
        print([v is A for v in values])
    "#});
}
