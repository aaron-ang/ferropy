use indoc::indoc;

use crate::differential::{self, assert_translation};
use crate::support::{Program, SNAPSHOT_RELEASE};

#[test]
fn stacked_decorators_apply_bottom_up() {
    differential::compare(indoc! {r#"
        from typing import Callable


        def trace(tag: str) -> Callable[[Callable[[int], int]], Callable[[int], int]]:
            print("factory", tag)

            def outer(f: Callable[[int], int]) -> Callable[[int], int]:
                print("apply", tag)

                def inner(x: int) -> int:
                    print("inner", tag)
                    return f(x) + 1

                return inner

            return outer


        def times(n: int) -> Callable[[Callable[[int], int]], Callable[[int], int]]:
            def deco(f: Callable[[int], int]) -> Callable[[int], int]:
                def run(x: int) -> int:
                    return f(x) * n

                return run

            return deco


        @trace("a")
        @times(3)
        @trace("b")
        def value(x: int) -> int:
            print("body", x)
            return x


        print(value(2))
    "#});
}

#[test]
fn memoized_recursion_through_decorated_name() {
    assert_translation!(indoc! {r"
        from typing import Callable


        def memo(f: Callable[[int], int]) -> Callable[[int], int]:
            cache: dict[int, int] = {}

            def run(n: int) -> int:
                if n in cache:
                    return cache[n]
                result = f(n)
                cache[n] = result
                return result

            return run


        @memo
        def fib(n: int) -> int:
            if n < 2:
                return n
            return fib(n - 1) + fib(n - 2)


        print(fib(30))
        print(fib(12))
    "});
}

#[test]
fn decorated_functions_are_values_and_nested_captures() {
    differential::compare(indoc! {r"
        from typing import Callable


        def wrap(f: Callable[[int], int]) -> Callable[[int], int]:
            def inner(x: int) -> int:
                return f(x) * 2

            return inner


        @wrap
        def add_one(x: int) -> int:
            return x + 1


        def use(f: Callable[[int], int]) -> int:
            return f(5)


        print(add_one(3))
        apply = add_one
        print(apply(5))
        print(use(add_one))


        def outer() -> int:
            def nested() -> int:
                return add_one(10)

            return nested()


        print(outer())
    "});
}

#[test]
fn decorator_that_returns_an_int() {
    differential::compare(indoc! {r"
        from typing import Callable


        def ten(f: Callable[[int], int]) -> int:
            return 10


        @ten
        def double(x: int) -> int:
            return x * 2


        print(double + 1)
    "});
}

#[test]
fn calls_before_definition_and_defaults() {
    differential::compare(indoc! {r#"
        from typing import Callable


        def call_later() -> int:
            return later(2)


        def tag(f: Callable[[int], int]) -> Callable[[int], int]:
            print("tag")
            return f


        @tag
        def later(x: int, y: int = 10) -> int:
            return x + y


        print(call_later())
    "#});
}

#[test]
fn decorator_that_raises_stops_the_module() {
    differential::compare_error(indoc! {r#"
        from typing import Callable


        def boom(f: Callable[[int], int]) -> int:
            raise ValueError("nope")


        @boom
        def never(x: int) -> int:
            return x


        print("unreached")
    "#});
}

#[test]
fn decorator_that_catches_exception_groups() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def guard(f: Callable[[int], int]) -> Callable[[int], int]:
            def run(x: int) -> int:
                try:
                    return f(x)
                except* ValueError as group:
                    print("caught", group.message, group.exceptions)
                return -1

            return run


        @guard
        def value(x: int) -> int:
            if x == 1:
                raise ExceptionGroup("one", [ValueError(x), ValueError("b")])
            if x == 2:
                raise ExceptionGroup("two", [ValueError(x), TypeError("t")])
            return x


        print(value(0), value(1))
        try:
            value(2)
        except* TypeError as rest:
            print(rest.message, rest.exceptions)
    "#});
}

#[test]
fn decorated_function_imported_from_another_module() {
    differential::compare(Program::from([
        (
            "input.py",
            indoc! {r"
                from typing import Callable

                from deco import helper


                def use(f: Callable[[int], int]) -> int:
                    return f(5)


                print(helper(1))
                print(use(helper))
            "},
        ),
        (
            "deco.py",
            indoc! {r"
                from typing import Callable


                def double(f: Callable[[int], int]) -> Callable[[int], int]:
                    def inner(x: int) -> int:
                        return f(x) * 2

                    return inner


                @double
                def helper(x: int) -> int:
                    return x + 1
            "},
        ),
    ]));
}

#[test]
fn rejects_decorators_on_functions_that_return_iterables() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Callable, Iterable, Iterator


        def returning(f: Callable[[], Iterable[int]]) -> int:
            return 1


        def taking(f: Callable[[Iterator[int]], int]) -> int:
            return 1


        @returning
        def values() -> Iterable[int]:
            return [1, 2]


        @taking
        def total(xs: Iterator[int]) -> int:
            result = 0
            for x in xs:
                result += x
            return result


        print(values, total)
    "}), @"input.py:13:5: error[unsupported-operation] a function that reads or returns an `Iterable` as a value that a variable or a container holds is not supported yet");
}

#[test]
fn rejects_decorators_on_methods_that_return_iterables() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Callable, Iterable, Iterator


        def one(a: 'A') -> int:
            return 1


        def returning(f: Callable[['A'], Iterable[int]]) -> Callable[['A'], int]:
            return one


        def taking(f: Callable[['A', Iterator[int]], int]) -> Callable[['A'], int]:
            return one


        class A:
            @returning
            def values(self) -> Iterable[int]:
                return [1]

            @taking
            def total(self, xs: Iterator[int]) -> int:
                return 1


        print(A().values(), A().total())
    "}), @"input.py:18:9: error[unsupported-operation] a function that reads or returns an `Iterable` as a value that a variable or a container holds is not supported yet");
}

#[test]
fn decorated_functions_take_iterables() {
    differential::compare(indoc! {"
        from typing import Callable, Iterable


        def pair(f: Callable[[Iterable[int]], int]) -> Callable[[int], int]:
            return lambda n: f([n, n + 1])


        @pair
        def total(xs: Iterable[int]) -> int:
            result = 0
            for x in xs:
                result += x
            return result


        print(total(1), total(5))
    "});
}

#[test]
fn decorators_on_nested_functions_with_closures_and_factories() {
    differential::compare(indoc! {r#"
        from typing import Callable


        def trace(tag: str) -> Callable[[Callable[[int], int]], Callable[[int], int]]:
            print("factory", tag)

            def outer(f: Callable[[int], int]) -> Callable[[int], int]:
                print("apply", tag)

                def inner(x: int) -> int:
                    print("inner", tag)
                    return f(x) + 1

                return inner

            return outer


        def outer(base: int) -> Callable[[int], int]:
            scale = 3

            def local_dec(f: Callable[[int], int]) -> Callable[[int], int]:
                def wrapped(x: int) -> int:
                    return f(x) * scale

                return wrapped

            @trace("a")
            @local_dec
            @trace("b")
            def step(x: int, extra: int = 2) -> int:
                return x + base + extra

            print(step(4))
            return step


        fn = outer(10)
        print(fn(5))
    "#});
}

#[test]
fn recursive_decorated_nested_function() {
    differential::compare(indoc! {"
        from typing import Callable


        def memo(f: Callable[[int], int]) -> Callable[[int], int]:
            cache: dict[int, int] = {}

            def run(n: int) -> int:
                if n in cache:
                    return cache[n]
                result = f(n)
                cache[n] = result
                return result

            return run


        def compute(limit: int) -> int:
            @memo
            def fib(n: int) -> int:
                if n < 2:
                    return n
                return fib(n - 1) + fib(n - 2)

            return fib(limit)


        print(compute(12))
    "});
}

#[test]
fn decorated_nested_function_from_parameter_and_in_loop() {
    differential::compare(indoc! {"
        from typing import Callable


        def add_n(n: int) -> Callable[[Callable[[int], int]], Callable[[int], int]]:
            def dec(f: Callable[[int], int]) -> Callable[[int], int]:
                def run(x: int) -> int:
                    return f(x) + n

                return run

            return dec


        def apply_param(
            dec: Callable[[Callable[[int], int]], Callable[[int], int]],
            v: int,
        ) -> int:
            @dec
            def f(x: int) -> int:
                return x * 2

            def caller(y: int) -> int:
                return f(y) + 1

            return caller(v)


        def in_loop() -> int:
            total = 0
            for i in range(3):
                @add_n(i)
                def step(x: int) -> int:
                    return x + 1

                total += step(10)
            return total


        print(apply_param(add_n(5), 7))
        print(in_loop())
    "});
}

#[test]
fn rejects_decorators_in_a_block() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Callable


        def wrap(f: Callable[[int], int]) -> Callable[[int], int]:
            return f


        for n in range(2):
            @wrap
            def step(x: int) -> int:
                return x

            print(step(n))
    "}), @"input.py:9:5: error[unsupported-syntax] decorator on a function defined in a block is not supported");
}

#[test]
fn overloads_run_the_implementation() {
    differential::compare(indoc! {r#"
        from typing import overload


        @overload
        def pick(x: int, *, double: bool = False) -> int: ...
        @overload
        def pick(x: str, *, double: bool = False) -> str: ...
        def pick(x: int | str, *, double: bool = False) -> int | str:
            if double:
                print("doubled")
            return x


        n: int = pick(1)
        print(pick(1) + 1)
        print(pick("ab") + "c")
        print(n * 2)
        print(pick(2, double=True))
        print(pick(x="q"))
    "#});
}

#[test]
fn functions_call_overloaded_functions() {
    differential::compare(indoc! {r#"
        from typing import Callable, TypeVar, overload

        F = TypeVar("F")


        def same(f: F) -> F:
            print("same")
            return f


        @overload
        def count(x: int) -> int: ...
        @overload
        def count(x: str) -> str: ...
        def count(x: int | str) -> int | str:
            if isinstance(x, int) and x > 0:
                return count(x - 1) + 1
            return x


        @overload
        def kept(x: int) -> int: ...
        @overload
        def kept(x: str) -> str: ...
        @same
        def kept(x: int | str) -> int | str:
            return x


        class Reader:
            def read(self) -> str:
                return count("m") + kept("k")


        def main() -> None:
            def nested() -> int:
                return count(2) + kept(3)

            later: Callable[[int], int] = lambda x: count(x)
            print(count(3) + 1, nested(), later(4), Reader().read())


        main()
    "#});
}

#[test]
fn rejects_call_between_overloads_and_their_implementation() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import overload


        @overload
        def pick(x: int) -> int: ...
        @overload
        def pick(x: str) -> str: ...


        print(pick(1))


        def pick(x: int | str) -> int | str:
            return x
    "}), @"input.py:10:7: error[possibly-unbound] calling `pick` where its definition may not have run is not supported");
}

#[test]
fn rejects_overloaded_function_as_value() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import overload


        @overload
        def pick(x: int) -> int: ...
        @overload
        def pick(x: str) -> str: ...
        def pick(x: int | str) -> int | str:
            return x


        f = pick
        print(f(1))
    "}), @"input.py:12:5: error[unsupported-operation] an overloaded function as a value is not supported");
}

#[test]
fn decorated_functions_take_objects_with_text_and_equality() {
    differential::compare(include_str!("../fixtures/decorated_objects.py"));
}

#[test]
fn overloads_take_objects_with_text_and_equality() {
    differential::compare(include_str!("../fixtures/overloaded_objects.py"));
}

#[test]
fn functions_call_functions_defined_after_overloads() {
    differential::compare(indoc! {r#"
        from typing import overload


        def early() -> str:
            return show(1) + later("x")


        @overload
        def show(x: int) -> str: ...
        @overload
        def show(x: str) -> str: ...
        def show(x: int | str) -> str:
            return f"show {x}"


        def later(x: str) -> str:
            return "later " + show(x)


        print(early())
    "#});
}

#[test]
fn overload_signatures_read_the_names_in_their_defaults() {
    differential::compare(indoc! {r#"
        from typing import overload

        START = 4


        @overload
        def show(x: int = START, *, k: int = -1, t: tuple[int, ...] = ()) -> int: ...
        @overload
        def show(x: str, *, k: int = ..., t: tuple[int, ...] = (1, START)) -> str: ...
        def show(x: int | str = START, *, k: int = -1, t: tuple[int, ...] = ()) -> int | str:
            print(k, t)
            return x


        print(show(1), show(), show("a", k=2))
    "#});
}

#[test]
fn overload_defaults_read_locals_that_share_a_deleted_name() {
    differential::compare(indoc! {"
        from typing import overload

        limit = 7


        def clear() -> None:
            global limit
            del limit


        def run(limit: int) -> None:
            @overload
            def show(x: int = limit) -> int: ...
            @overload
            def show(x: str) -> str: ...
            def show(x: int | str = 1) -> int | str:
                return x

            print(show(2), show('a'))


        clear()
        run(1)
    "});
}

#[test]
fn overload_defaults_read_a_deleted_module_name() {
    differential::compare_error(indoc! {"
        from typing import overload

        limit = 7


        def clear() -> None:
            global limit
            del limit


        def run() -> None:
            @overload
            def show(x: int = limit) -> int: ...
            @overload
            def show(x: str) -> str: ...
            def show(x: int | str = 1) -> int | str:
                return x

            print(show(2), show('a'))


        run()
        clear()
        run()
    "});
}

#[test]
fn overload_defaults_read_a_deleted_name_that_the_function_assigned() {
    differential::compare_error(indoc! {"
        from typing import overload

        limit = 7


        def clear() -> None:
            global limit
            del limit


        def run() -> None:
            global limit
            limit = 2
            clear()

            @overload
            def show(x: int = limit) -> int: ...
            @overload
            def show(x: str) -> str: ...
            def show(x: int | str = 1) -> int | str:
                return x

            print(show(2), show('a'))


        run()
    "});
}

#[test]
fn rejects_overload_signatures_that_run_code() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from collections.abc import Callable
        from typing import overload


        def noisy(f: Callable[[int], int]) -> Callable[[int], int]:
            print("noisy")
            return f


        def number() -> int:
            print("number")
            return 1


        @overload
        @noisy
        def show(x: int) -> int: ...
        @overload
        def show(x: str, y: int = number(), z: tuple[int, ...] = (1, number())) -> str: ...
        def show(x: int | str, y: int = 1, z: tuple[int, ...] = ()) -> int | str:
            return x


        print(show(1))
    "#}), @"
    input.py:16:1: error[unsupported-syntax] a decorator on an overload signature is not supported
    input.py:19:27: error[unsupported-syntax] this default of an overload signature is not supported
    input.py:19:58: error[unsupported-syntax] this default of an overload signature is not supported
    ");
}

#[test]
fn rejects_overload_named_by_an_expression_that_runs_code() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import overload


        @(print("marker") or overload)
        def show(x: int) -> int: ...
        @overload
        def show(x: str) -> str: ...
        def show(x: int | str) -> int | str:
            return x


        print(show(1))
    "#}), @"
    input.py:4:22: error[unsupported-syntax] a function the program does not define as a value is not supported yet
    input.py:8:5: error[unsupported-syntax] redefinition of function `show` is not supported
    ");
}

#[test]
fn rejects_typing_decorators_that_can_be_unbound() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import TYPE_CHECKING

        if TYPE_CHECKING:
            import typing
            from typing import final, overload


        @overload
        def show(x: int) -> int: ...
        @typing.overload
        def show(x: str) -> str: ...
        def show(x: int | str) -> int | str:
            return x


        class Base:
            def run(self) -> int:
                return 1


        @final
        class Derived(Base):
            @typing.override
            def run(self) -> int:
                return 2


        print(show(1), Derived().run())
    "}), @"
    input.py:8:2: error[possibly-unbound] reading `overload` before every path assigns it is not supported
    input.py:10:2: error[possibly-unbound] reading `typing` before every path assigns it is not supported
    input.py:21:2: error[possibly-unbound] reading `final` before every path assigns it is not supported
    input.py:23:6: error[possibly-unbound] reading `typing` before every path assigns it is not supported
    ");
}

// A type checker does not compare what the implementation returns with the
// signatures, so a result that does not convert raises at the call. CPython
// returns it.
#[test]
fn overload_results_convert_to_the_type_of_the_signature() {
    differential::native_prints(
        indoc! {r#"
            from typing import overload


            @overload
            def show(x: int) -> int: ...
            @overload
            def show(x: str) -> int | str: ...
            def show(x: int | str) -> int | str:
                return "text"


            print(show("a"))
            try:
                print(show(1))
            except TypeError as error:
                print(error)
        "#},
        "3.14",
        "text\nexpected a number, got str\n",
    );
}

#[test]
fn rejects_overload_default_that_can_be_unbound() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import overload


        def flag() -> bool:
            return False


        if flag():
            START = 1


        @overload
        def late(x: int = START) -> int: ...
        @overload
        def late(x: str) -> str: ...
        def late(x: int | str = 1) -> int | str:
            return x


        print(late())
    "}), @"input.py:13:19: error[possibly-unbound] reading `START` before every path assigns it is not supported");
}

#[test]
fn decorated_methods_bind_the_object_and_dispatch() {
    differential::compare(include_str!("../fixtures/decorated_methods.py"));
}

#[test]
fn decorated_methods_run_their_decorators_in_the_class_body() {
    differential::compare(include_str!("../fixtures/decorated_method_evaluation.py"));
}

#[test]
fn decorated_methods_call_themselves_through_the_class() {
    differential::compare(include_str!("../fixtures/decorated_method_recursion.py"));
}

#[test]
fn decorated_methods_and_overrides_take_the_same_arguments() {
    differential::compare(include_str!("../fixtures/decorated_method_arguments.py"));
}

#[test]
fn decorated_methods_of_generic_classes() {
    differential::compare(include_str!("../fixtures/decorated_generic_methods.py"));
}

#[test]
fn decorated_methods_take_and_return_objects() {
    differential::compare(include_str!("../fixtures/decorated_method_objects.py"));
}

#[test]
fn decorated_methods_that_other_modules_inherit() {
    differential::compare(Program::from([
        (
            "dmod.py",
            indoc! {r#"
                from collections.abc import Callable
                from typing import TypeVar

                R = TypeVar("R")
                S = TypeVar("S")


                def mark(function: Callable[[S], R]) -> Callable[[S], R]:
                    print("mark")

                    def inner(self: S) -> R:
                        print("call")
                        return function(self)

                    return inner


                class Base:
                    def __init__(self, n: int) -> None:
                        self.n = n

                    @mark
                    def twice(self) -> int:
                        return self.value() * 2

                    def value(self) -> int:
                        return self.n


                class Failure(Exception):
                    @mark
                    def describe(self) -> str:
                        return f"{self.args} {self}"
            "#},
        ),
        (
            "input.py",
            indoc! {r#"
                import dmod
                from dmod import Base, Failure, mark


                class Sub(Base):
                    def value(self) -> int:
                        return 10

                    @mark
                    def twice(self) -> int:
                        return super().twice() + Base.twice(self)


                class Quiet(Sub):
                    pass


                class Worse(Failure):
                    @dmod.mark
                    def more(self) -> str:
                        return "more " + self.describe()


                def total(base: Base) -> int:
                    return base.twice()


                print(total(Base(1)), total(Sub(2)), Quiet(3).twice(), dmod.Base.twice(Sub(1)))
                try:
                    raise Worse("bad", 1)
                except Failure as failure:
                    print(failure.describe())
                    if isinstance(failure, Worse):
                        print(failure.more())
            "#},
        ),
    ]));
}

#[test]
fn decorated_methods_that_return_the_object() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable
        from typing import Self, TypeVar

        F = TypeVar("F")
        S = TypeVar("S")


        def chain(function: Callable[[S, int], S]) -> Callable[[S, int], S]:
            def inner(self: S, value: int) -> S:
                print("chain", value)
                return function(self, value)

            return inner


        def same(function: F) -> F:
            return function


        class Builder:
            def __init__(self) -> None:
                self.parts: list[int] = []

            @same
            def add(self, value: int) -> Self:
                self.parts.append(value)
                return self

            @chain
            def put(self, value: int) -> "Builder":
                self.parts.append(value)
                return self

            @same
            def nothing(self) -> None:
                self.parts.append(0)


        class More(Builder):
            def extra(self) -> int:
                return len(self.parts)


        print(More().add(1).add(2).extra(), Builder().put(3).put(4).parts)
        more = More()
        more.add(4).nothing()
        print(more.parts, more.nothing())
        b: Builder | None = more
        if b is not None:
            b.add(3)
        print(b.parts if b else None)
    "#});
}

#[test]
fn builtins_that_replace_a_method_do_not_take_the_object() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable
        from typing import Any


        def text(function: "Callable[[C], str]") -> Callable[[object], str]:
            return repr


        class C:
            def __repr__(self) -> str:
                return "C()"

            @text
            def m(self) -> str:
                return "m"


        c = C()
        print(C.m(c))
        try:
            print(c.m())
        except TypeError:
            print("TypeError")
    "#});
}

#[test]
fn overloaded_methods_run_the_implementation() {
    differential::compare(indoc! {r#"
        from typing import overload


        class C:
            K = 3

            @overload
            def m(self, x: int = K) -> int: ...
            @overload
            def m(self, x: str) -> str: ...
            def m(self, x: int | str = K) -> int | str:
                return x

            @overload
            @staticmethod
            def s(x: int) -> int: ...
            @overload
            @staticmethod
            def s(x: str) -> str: ...
            @staticmethod
            def s(x: int | str) -> int | str:
                return x


        class D(C):
            pass


        print(C().m() + 1, C().m("a") + "b", C.s(2) + 1, D.s("x") + "y", D().m("q"))
    "#});
}

#[test]
fn rejects_decorated_methods_that_do_not_bind_as_functions() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import TypeVar

        from collections.abc import Callable, Iterator

        F = TypeVar("F")


        class Base:
            pass


        def same(function: F) -> F:
            return function


        def number(function: "Callable[[A], int]") -> int:
            return 3


        def early(function: Callable[[Base], int]) -> Callable[[Base], int]:
            print(function(Base()))
            return function


        class A(Base):
            @number
            def count(self) -> int:
                return 1

            @property
            @same
            def size(self) -> int:
                return 1

            @staticmethod
            @same
            def none(value: int) -> int:
                return value

            @same
            @classmethod
            def build(cls) -> int:
                return 1

            @same
            def items(self) -> Iterator[int]:
                yield 1

            @early
            def wide(self: Base) -> int:
                return 1

            @same
            def __init__(self) -> None:
                self.x = 1
    "#}), @"
    input.py:26:5: error[unsupported-syntax] decorator that makes a method something other than a function is not supported
    input.py:30:5: error[unsupported-syntax] `staticmethod`, `classmethod` or a property with another decorator is not supported
    input.py:35:5: error[unsupported-syntax] `staticmethod`, `classmethod` or a property with another decorator is not supported
    input.py:41:5: error[unsupported-syntax] `staticmethod`, `classmethod` or a property with another decorator is not supported
    input.py:50:20: error[unsupported-syntax] decorated method that takes objects of another class than its own is not supported
    input.py:54:9: error[unsupported-syntax] decorator on `__init__` is not supported
    ");
}

// ty does not compare a method with the one that it overrides where a decorator
// returns a `Callable`.
#[test]
fn rejects_decorated_overrides_of_another_type() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from collections.abc import Callable
        from typing import TypeVar

        F = TypeVar("F")
        S = TypeVar("S")
        A = TypeVar("A")
        R = TypeVar("R")


        def same(function: F) -> F:
            return function


        def text(function: Callable[[S], R]) -> Callable[[S], str]:
            return lambda self: "x"


        def keep(function: Callable[[S, A], R]) -> Callable[[S, A], R]:
            return function


        class Base:
            def plain(self) -> int:
                return 1

            @text
            def shown(self) -> int:
                return 1

            @keep
            def take(self, value: int) -> int:
                return value

            @keep
            def more(self, value: int) -> int:
                return value

            def least(self, value: int = 1) -> int:
                return value

            def every(self, *values: int) -> int:
                return len(values)


        class Changed(Base):
            @text
            def plain(self) -> int:
                return 1

            def shown(self) -> int:
                return 1

            def take(self, value: str) -> int:
                return 1

            def more(self, value: int, *, scale: int) -> int:
                return value * scale

            @keep
            def least(self, value: int) -> int:
                return value

            @text
            def every(self) -> int:
                return 1


        class Fits(Base):
            def shown(self) -> str:
                return "y"

            def take(self, value: int, extra: int = 2, *rest: int) -> int:
                return value + extra

            @keep
            def more(self, value: int) -> int:
                return value


        class First:
            @text
            def both(self) -> int:
                return 1


        class Second:
            def both(self) -> int:
                return 2


        class Joined(First, Second):
            pass
    "#}), @"
    input.py:47:9: error[unsupported-syntax] overriding method `plain` of `Base` with one that can have another type is not supported
    input.py:50:9: error[incompatible-method-override] Invalid override of method `shown`: Definition is incompatible with `Base.shown`
    input.py:53:9: error[incompatible-method-override] Invalid override of method `take`: Definition is incompatible with `Base.take`
    input.py:56:9: error[incompatible-method-override] Invalid override of method `more`: Definition is incompatible with `Base.more`
    input.py:60:9: error[unsupported-syntax] overriding method `least` of `Base` with one that can have another type is not supported
    input.py:64:9: error[unsupported-syntax] overriding method `every` of `Base` with one that can have another type is not supported
    input.py:91:7: error[unsupported-syntax] inheriting `both` from `First` and `Second`, which define it differently, is not supported
    ");
}

// The marker returns its method unchanged. CPython needs the `ferropy`
// package to run the source, so the output is compared with a literal.
#[test]
fn native_markers_on_methods_leave_them_unchanged() {
    differential::native_prints(
        indoc! {"
        from collections.abc import Iterator

        from ferropy import native


        class A:
            @native
            def __init__(self, start: int) -> None:
                self.start = start

            @native
            def one(self) -> int:
                return self.start

            @native
            def count(self, stop: int) -> Iterator[int]:
                yield from range(self.start, stop)


        print(A(1).one(), list(A(1).count(3)))
    "},
        SNAPSHOT_RELEASE,
        "1 [1, 2]\n",
    );
}

#[test]
fn rejects_native_markers_elsewhere() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from ferropy import native


        @native
        class A:
            pass


        @native
        @native
        def two() -> int:
            return 2
    "}), @"
    input.py:4:1: error[native-marker] native marker on a class is not supported
    input.py:4:1: error[unsupported-syntax] class decorator is not supported yet
    input.py:9:1: error[native-marker] native marker with another decorator is not supported
    ");
}

#[test]
fn rejects_decorated_methods_that_super_reads_from_a_class() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import TypeVar

        F = TypeVar("F")

        def same(function: F) -> F:
            return function


        class A:
            @same
            def plain(self, a: int, b: int = 1) -> int:
                return a + b


        class B(A):
            @classmethod
            def up(cls) -> int:
                return super().plain(cls(), 1)
    "#}), @"input.py:18:16: error[unsupported-syntax] method `plain` as a value is not supported yet");
}

#[test]
fn decorated_methods_take_keywords_and_unpacked_arguments() {
    differential::compare(indoc! {r#"
        from typing import TypeVar

        F = TypeVar("F")


        def same(function: F) -> F:
            return function


        class A:
            @same
            def plain(self, a: int, b: int = 1) -> int:
                return a * 10 + b

            @same
            def kw(self, *, x: int, y: int = 2) -> int:
                return x - y


        class B(A):
            @same
            def plain(self, a: int, b: int = 5) -> int:
                return a * 100 + b


        @same
        def twice(a: int, b: int = 1) -> int:
            return 2 * (a + b)


        def run() -> None:
            a = A()
            b = B()
            print(a.plain(1, b=2), a.plain(*[3]), a.plain(a=5))
            print(a.plain(**{"a": 4, "b": 6}), a.plain(*[7], **{"b": 8}))
            print(b.plain(b=9, a=2), b.plain(*[2], **{"b": 8}))
            print(A.plain(a, 4, b=3), A.plain(a, 4, **{"b": 2}))
            print(a.kw(x=5), a.kw(y=1, x=5), a.kw(**{"x": 9}))
            print(twice(1, b=2), twice(*[3]), twice(**{"a": 4}))
            m: dict[str, int] = {"a": 2}
            n: dict[str, int] = {"a": 3, "b": 1}
            try:
                print(a.plain(**m, **n))
            except TypeError:
                print("duplicate")
            k: dict[str, int] = {"x": 2}
            try:
                print(a.kw(x=1, **k))
            except TypeError:
                print("duplicate keyword")


        run()
    "#});
}

#[test]
fn rejects_decorated_overrides_whose_types_ty_displays_alike() {
    insta::assert_snapshot!(differential::rejected([
        (
            "input.py",
            indoc! {r#"
                from collections.abc import Callable
                from typing import TypeVar

                import other

                S = TypeVar("S")
                R = TypeVar("R")


                def log(f: Callable[[S], R]) -> Callable[[S], R]:
                    return f


                class P:
                    def __init__(self) -> None:
                        self.n = "here"


                class A:
                    @log
                    def f(self) -> P:
                        return P()

                    @log
                    def g(self) -> int | str | None | float | bytes | list[int] | dict[str, int] | tuple[int, int]:
                        return 1


                class B(A):
                    @log
                    def f(self) -> other.P:
                        return other.P()

                    @log
                    def g(self) -> int | str | None | float | bytes | list[int] | dict[str, int] | list[str]:
                        return ["z"]


                print(B().f().n)
            "#},
        ),
        (
            "other.py",
            indoc! {r#"
                class P:
                    def __init__(self) -> None:
                        self.n = "other"
            "#},
        ),
    ]), @"
    input.py:31:9: error[unsupported-syntax] overriding method `f` of `A` with one that can have another type is not supported
    input.py:35:9: error[unsupported-syntax] overriding method `g` of `A` with one that can have another type is not supported
    ");
}

#[test]
fn param_spec_decorators_forward_keywords_and_omitted_defaults() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        from collections.abc import Callable
        from typing import Concatenate, ParamSpec, TypeVar

        P = ParamSpec("P")
        R = TypeVar("R")


        def logged(f: Callable[P, R]) -> Callable[P, R]:
            def inner(*args: P.args, **kwargs: P.kwargs) -> R:
                print("log", len(args), sorted(kwargs))
                return f(*args, **kwargs)

            return inner


        def with_self[**Q, T](f: Callable[Concatenate[T, Q], int]) -> Callable[Concatenate[T, Q], int]:
            def inner(self: T, *args: Q.args, **kwargs: Q.kwargs) -> int:
                return f(self, *args, **kwargs) + 100

            return inner


        class Box:
            def __init__(self, n: int) -> None:
                self.n = n

            @logged
            def get(self, step: int = 1, *, scale: int = 1) -> int:
                return self.n * step * scale

            @with_self
            def bump(self, k: int) -> int:
                return self.n + k


        @logged
        def add(x: int, y: int = 2) -> int:
            return x + y


        b = Box(5)
        print(b.get(), b.get(step=2), b.get(scale=3, step=2))
        print(b.bump(k=1), b.bump(2))
        print(add(1), add(x=3), add(1, y=5))
    "#},
    );
}

#[test]
fn param_spec_decorators_cache_by_arguments_and_recurse_through_the_name() {
    differential::compare_since(
        "3.12",
        indoc! {"
        from collections.abc import Callable

        def memo[**P](f: Callable[P, int]) -> Callable[P, int]:
            cache: dict[str, int] = {}

            def inner(*args: P.args, **kwargs: P.kwargs) -> int:
                key = str(args) + str(kwargs)
                if key not in cache:
                    cache[key] = f(*args, **kwargs)
                return cache[key]

            return inner


        @memo
        def fib(n: int) -> int:
            return n if n < 2 else fib(n - 1) + fib(n - 2)


        class A:
            @memo
            def m(self, k: int) -> int:
                return k


        print(fib(30), A().m(3), A().m(k=4))
    "},
    );
}
