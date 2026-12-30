//! Methods that code reads as values: a bound method through an object, a
//! plain function through a class, and a class method bound to its class.

use indoc::indoc;

use crate::{differential, support::Program};

#[test]
fn methods_read_as_values_match_cpython() {
    differential::compare(include_str!("../fixtures/method_reads.py"));
}

#[test]
fn methods_read_across_modules_match_cpython() {
    differential::compare(Program::fixture("method_reads_modules", "main.py"));
}

#[test]
fn method_values_follow_the_class_of_each_object() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class A:
            def __init__(self, n: int) -> None:
                self.n = n
                self.cb: Callable[..., int] = self.add

            def add(self, k: int = 1) -> int:
                return self.n + k

            def reader(self) -> Callable[..., int]:
                held = self.add
                return held

            @staticmethod
            def twice(k: int) -> int:
                return k * 2

            @classmethod
            def make(cls, n: int) -> "A":
                return cls(n)


        class B(A):
            def add(self, k: int = 1) -> int:
                return self.n + 10 * k


        class C(B):
            pass


        def run(obj: A | B) -> int:
            fn = obj.add
            return fn(1)


        a = A(3)
        b = B(4)
        c = C(5)
        print(a.cb(2), a.reader()(7))
        print(run(a), run(b), run(c))
        fs: list[Callable[..., int]] = []
        for o in [a, b, c]:
            fs.append(o.add)
        print([fn(2) for fn in fs])
        print(c.add == B.add, c.add == A.add)
        ms = c.make
        print(ms(1).n, C.make(2).n)
        cm = C.make
        print(cm(9).n, cm == C.make)
        print(A.twice(4), a.twice(5), A.twice == a.twice)
        print(a.reader() == a.add, a.add == b.add)
        print(a.cb == a.add)
    "#});
}

#[test]
fn method_values_pass_to_containers_functions_and_classes() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def inc(x: int) -> int:
            return x + 1


        class Base:
            def __init__(self, on: Callable[[int], int]) -> None:
                self.on = on

            def method(self) -> int:
                return self.on(1)

            @staticmethod
            def static(x: int) -> int:
                return x


        base = Base(inc)
        held: list[Callable[..., int]] = [base.method, Base.static]
        print(held[0](), held[1](2))


        def use(f: Callable[[], int]) -> int:
            return f()


        def many(*fs: Callable[[int], int]) -> int:
            return len(fs)


        print(use(base.method), many(Base.static), Base(Base.static).on(4))


        class Registry:
            def __init__(self) -> None:
                self.seen: list[str] = []

            def add(self, f: Callable[[int], int]) -> Callable[[int], int]:
                self.seen.append("x")
                return f


        r = Registry()


        @r.add
        def one(x: int) -> int:
            return x + 1


        print(one(1), r.seen)
    "#});
}

#[test]
fn method_values_of_held_classes_follow_the_runtime_class() {
    differential::compare(indoc! {r#"
        class A:
            @classmethod
            def make(cls) -> "A":
                return cls()

            def name(self) -> str:
                return "a"


        class B(A):
            def name(self) -> str:
                return "b"


        class C(A):
            pass


        def use(kind: type[A]) -> str:
            make = kind.make
            return make().name()


        print(use(A), use(B), use(C))
    "#});
}

#[test]
fn method_values_of_generic_exception_and_variadic_classes_match_cpython() {
    differential::compare(include_str!("../fixtures/method_reads_edges.py"));
}

#[test]
fn annotations_that_allow_a_callable_admit_methods() {
    differential::compare(include_str!("../fixtures/method_value_annotations.py"));
}

#[test]
fn method_values_in_builtins_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class A:
            def __init__(self, n: int) -> None:
                self.n = n

            def add(self, k: int = 1) -> int:
                return self.n + k


        a = A(3)
        xs = [1, 2]
        print(list(map(a.add, xs)))
        print(list(filter(a.add, xs)))
        print(sorted(xs, key=a.add))
        print(sorted(xs, key=A.add))
    "}), @"
    input.py:11:16: error[unsupported-syntax] method `add` as a value is not supported yet
    input.py:12:19: error[unsupported-syntax] method `add` as a value is not supported yet
    input.py:13:22: error[unsupported-syntax] method `add` as a value is not supported yet
    input.py:14:7: error[no-matching-overload] No overload of function `sorted` matches arguments
    input.py:14:22: error[unsupported-syntax] method `add` as a value is not supported yet
    ");
}

#[test]
fn unsupported_method_reads_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import overload


        class A:
            def __init__(self, n: int) -> None:
                self.n = n

            @overload
            def ov(self, k: int) -> int: ...
            @overload
            def ov(self, k: str) -> str: ...
            def ov(self, k: int | str) -> int | str:
                return k

            def __add__(self, other: int) -> int:
                return self.n + other


        class B(A):
            def sup(self) -> object:
                return super().ov


        a = A(1)
        f = a.ov
        h = A.ov
        g = a.__add__
        xs: list[int] = []
        k = xs.append
    "}), @"
    input.py:21:16: error[unsupported-syntax] method `ov` as a value is not supported yet
    input.py:25:5: error[unsupported-syntax] method `ov` as a value is not supported yet
    input.py:26:5: error[unsupported-syntax] method `ov` as a value is not supported yet
    input.py:27:5: error[unsupported-syntax] attribute `__add__` is not supported yet
    input.py:29:5: error[unsupported-syntax] attribute access is not supported yet
    ");
}

#[test]
fn generator_method_values_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterator


        class A:
            def __init__(self, n: int) -> None:
                self.n = n

            def gen(self) -> Iterator[int]:
                yield self.n


        a = A(3)
        f = a.gen
        print(list(f()))
    "}), @"
    input.py:13:5: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    input.py:14:12: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    ");
}

#[test]
fn async_method_values_are_rejected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class A:
            async def one(self, n: int) -> int:
                return n

            @classmethod
            async def two(cls) -> int:
                return 2

            @staticmethod
            async def three() -> int:
                return 3


        held: list[object] = [A().one, A.one, A.two, A.three]
        print(len(held))
    "}), @"
    input.py:14:23: error[unsupported-syntax] method `one` as a value is not supported yet
    input.py:14:32: error[unsupported-syntax] method `one` as a value is not supported yet
    input.py:14:39: error[unsupported-syntax] method `two` as a value is not supported yet
    input.py:14:46: error[unsupported-syntax] method `three` as a value is not supported yet
    ");
}
