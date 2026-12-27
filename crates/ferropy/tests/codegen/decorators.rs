use indoc::indoc;

use crate::differential::{self, assert_translation};
use crate::support::Program;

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
fn decorated_function_imported_from_another_module() {
    differential::compare(Program::from([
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
    ]));
}

#[test]
fn rejects_registry_method_as_decorator() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Callable


        class Registry:
            def add(self, f: Callable[[int], int]) -> Callable[[int], int]:
                return f


        r = Registry()


        @r.add
        def one(x: int) -> int:
            return x + 1


        print(one(1))
    "}), @"input.py:12:2: error[unsupported-syntax] method `add` as a value is not supported yet");
}

#[test]
fn rejects_decorators_on_nested_and_generator_functions() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Callable


        def wrap(f: Callable[[int], int]) -> Callable[[int], int]:
            return f


        def outer() -> int:
            @wrap
            def inner(x: int) -> int:
                return x

            return inner(1)


        def counted(n: int) -> int:
            @wrap
            def step(x: int) -> int:
                return x + n

            return step(1)


        print(outer())
        print(counted(2))
    "}), @"
    input.py:9:5: error[unsupported-syntax] decorator on a nested function is not supported
    input.py:17:5: error[unsupported-syntax] decorator on a nested function is not supported
    ");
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
fn rejects_decorated_generators() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Callable, Iterator, TypeVar

        F = TypeVar('F', bound=Callable[..., object])


        def keep(f: F) -> F:
            return f


        @keep
        def count(n: int) -> Iterator[int]:
            yield n


        print(list(count(2)))
    "}), @"
    input.py:10:1: error[unsupported-syntax] decorator on a generator function is not supported
    input.py:15:12: error[unsupported-syntax] generator outside a `for` statement, a comprehension, an assignment to a name, a `return`, a `yield from`, an argument of the program's own function, `set()`, `frozenset()`, a set method or the iterable of `min()`, `max()` or `sorted()` is not supported yet
    ");
}
