use indoc::indoc;

use crate::{differential, support::Program};

#[test]
fn type_variables() {
    differential::compare(include_str!("../fixtures/generic_functions.py"));
}

#[test]
fn type_parameter_lists() {
    differential::compare_since(
        "3.12",
        indoc! {"
            def first[T](items: list[T], default: T) -> T:
                for item in items:
                    return item
                return default


            def swap[A, B](pair: tuple[A, B]) -> tuple[B, A]:
                a, b = pair
                return b, a


            def largest[N: (int, float)](xs: list[N]) -> N:
                best = xs[0]
                for x in xs:
                    if x > best:
                        best = x
                return best


            def split[S: str](text: S) -> list[str]:
                return text.split()


            def shadowed[T](T: T) -> T:
                return T


            def outer[T](x: T) -> list[T]:
                def inner[U](y: U, z: T) -> tuple[U, T]:
                    return y, z

                return [inner(1, x)[1], inner('a', x)[1]]


            print(first([1, 2], 0) + 1, first(['q'], 'a') + 'b')
            print(swap((1, 'a')), largest([1, 3, 2]) + 1, largest([1.5, 2]))
            print(split('a b'), shadowed(1) + 1, outer('x')[0] + 'y')
        "},
    );
}

#[test]
fn type_parameter_defaults() {
    differential::compare_since(
        "3.13",
        indoc! {"
            from typing import TypeVar

            U = TypeVar('U', default=int)


            def first[T = int](items: list[T]) -> T:
                return items[0]


            def last(items: list[U]) -> U:
                return items[-1]


            print(first([1]) + 1, first(['a']) + 'b', last([1.5]) + 1)
        "},
    );
}

#[test]
fn variadic_parameters_of_type_variables() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable
        from typing import TypeVar

        T = TypeVar("T")


        def collect(*args: T) -> list[T]:
            return [arg for arg in args]


        def named(**values: T) -> list[T]:
            return [values[name] for name in values]


        def forward(*args: T, last: T, **values: T) -> list[T]:
            return [*collect(*args, last), *named(**values)]


        def apply(function: Callable[[T], T], *args: T) -> list[T]:
            return [function(arg) for arg in args]


        def pick(first: T, second: T, other: T | None = None) -> T:
            return second if other is None else other


        def negated(n: int) -> int:
            return -n


        print(collect(1, 2)[0] + 1, collect("a", "b")[1] + "!", collect(b"c"))
        print(collect(1, *[2, 3], 4), collect(*("a", "b"), "c"))
        print(forward(1, 2, last=3, x=4), forward(last="a", **{"x": "b"}))
        print(apply(negated, 1, 2))
        pair = (1, 2)
        print(pick(*pair) + 1, pick(*pair, other=5), pick(*("a", "b", "c")) + "!")
    "#});
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable, Iterable
        from typing import TypeVar

        T = TypeVar('T')


        def count(*args: T, **values: T) -> int:
            return len(args) + len(values)


        def second(first: int, second: T) -> int:
            return first


        def functions(*args: Callable[[int], int]) -> int:
            return len(args)


        def each(first: int, items: Iterable[int]) -> int:
            return first


        def increment(n: int) -> int:
            return n + 1


        count(range(3))
        count(increment)
        count(n for n in [1])
        count(*[1], {'a': 1}.keys())
        count(x=range(3))
        count(*[1], x=int)
        second(*(1,), range(3))
        functions(increment)
        each(*(1,), range(3))
        count(*range(3))
    "}), @"
    input.py:27:7: error[unsupported-operation] passing a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:29:7: error[unsupported-operation] passing a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:30:13: error[unsupported-operation] passing a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:31:9: error[unsupported-operation] passing a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:32:15: error[unsupported-operation] passing a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:33:15: error[unsupported-operation] passing a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:35:13: error[unsupported-operation] passing a class, an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:36:7: error[unsupported-type] `*range(3)` has type range
    input.py:36:8: error[unsupported-type] `range(3)` has type range
    ");
}

#[test]
fn type_variables_in_other_scopes_and_modules() {
    differential::compare([
        (
            "main.py",
            indoc! {"
                import shapes
                from shapes import T, twice


                def last(items: list[T]) -> T:
                    return items[-1]


                def local() -> None:
                    from shapes import T as Q

                    def inner(q: Q) -> Q:
                        return q

                    print(inner(3) + 1, inner('z') + 'y')


                print(last(twice(2)) + 1, last(shapes.twice('a')) + 'b')
                local()
            "},
        ),
        (
            "shapes.py",
            indoc! {"
                from typing import TypeVar

                import cycle

                T = TypeVar('T')


                def twice(x: T) -> list[T]:
                    return [cycle.same(x), x]
            "},
        ),
        (
            "cycle.py",
            indoc! {"
                from typing import TypeVar

                U = TypeVar('U')


                def same(x: U) -> U:
                    from shapes import T

                    def inner(y: T) -> T:
                        return y

                    return inner(x)
            "},
        ),
    ]);
}

#[test]
fn modules_import_type_variables_that_ran_earlier() {
    differential::compare([
        (
            "main.py",
            indoc! {"
                import first
                import second
                import third

                print('done')
            "},
        ),
        (
            "first.py",
            indoc! {"
                from typing import TypeVar

                T = TypeVar('T')
            "},
        ),
        ("second.py", "from first import T\n"),
        ("third.py", "from second import T\n"),
    ]);
}

#[test]
fn rejects_type_variables_imported_over_values() {
    insta::assert_snapshot!(differential::rejected(Program::from([
        ("input.py", "import second\nfrom second import T\n"),
        ("first.py", "from typing import TypeVar\n\nT = TypeVar('T')\n"),
        (
            "second.py",
            "for T in range(0):\n    pass\nfrom first import T\n",
        ),
    ])), @"second.py:3:19: error[unsupported-operation] importing the type variable or alias `T` over a value is not supported");
}

#[test]
fn rejects_type_variables_without_one_representation() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import Any, ParamSpec, TypeVar

        T = TypeVar('T')
        P = ParamSpec('P')
        D = TypeVar('D', bound=Any)
        C = TypeVar('C', int, str)


        def identity(x: T) -> T:
            print(T)
            return x


        def dynamic(x: D) -> D:
            return x


        def add(a: C, b: C) -> C:
            return a + b


        def distinct(xs: list[T]) -> set[T]:
            return {x for x in xs}


        print(identity(identity), identity(int))
    "}), @"
    input.py:4:5: error[unsupported-type] `ParamSpec('P')` has type ParamSpec
    input.py:10:11: error[unsupported-type] `T` has type TypeVar
    input.py:14:16: error[dynamic-type] `D` has type D@dynamic
    input.py:14:22: error[dynamic-type] `D` has type D@dynamic
    input.py:19:12: error[unsupported-union] `a` has type variable type C@add where it needs one type
    input.py:19:16: error[unsupported-union] `b` has type variable type C@add where it needs one type
    input.py:23:13: error[unhashable-type] `x` has type T@distinct, which is not provably hashable
    input.py:26:16: error[invalid-argument-type] Argument to function `identity` is incorrect: Expected `def identity(x: Never) -> Never`, found `def identity(x: def identity(x: Never) -> Never) -> def identity(x: Never) -> Never`
    input.py:26:27: error[unsupported-type] `identity(int)` has type <class 'int'>
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import TypeVar


        def outer(n: int) -> None:
            if n > 5:
                T = TypeVar('T')

            def inner(x: T) -> T:
                return x

            print(inner(1))


        def local() -> None:
            U = TypeVar('U')


        V = TypeVar('V')
        del V


        def parameters[**P](x: int) -> int:
            return x


        def variadic[*Ts](x: int) -> int:
            return x
    "}), @"
    input.py:6:9: error[unsupported-syntax] type variable or alias declared in a block, a class or a function is not supported
    input.py:15:5: error[unsupported-syntax] type variable or alias declared in a block, a class or a function is not supported
    input.py:19:5: error[unsupported-syntax] deleting the function, import, type variable or type alias `V` is not supported
    input.py:22:5: error[unsupported-syntax] `ParamSpec` or `TypeVarTuple` type parameter is not supported
    input.py:26:5: error[unsupported-syntax] `ParamSpec` or `TypeVarTuple` type parameter is not supported
    ");
}

#[test]
fn rejects_type_variables_that_stand_for_iterators() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable, Iterator
        from typing import TypeVar

        T = TypeVar('T')
        K = TypeVar('K')


        def identity(x: T) -> T:
            return x


        def apply(f: Callable[[T], K], x: T) -> K:
            return f(x)


        def items(n: int) -> Iterator[int]:
            return (i for i in range(n))


        for x in identity(x for x in [1]):
            print(x)
        print(apply(len, 'a'))
        for x in apply(items, 2):
            print(x)
    "}), @"
    input.py:20:19: error[unsupported-operation] type variable or `object` that stands for a generator or an `Iterable` is not supported
    input.py:23:16: error[unsupported-operation] type variable or `object` that stands for a generator or an `Iterable` is not supported
    ");
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Iterable
        from typing import TypeVar

        T = TypeVar('T')


        def identity(x: T) -> T:
            return x


        def each(xs: Iterable[int]) -> None:
            for x in identity(xs):
                print(x)


        each([1])
    "}), @"input.py:12:23: error[unsupported-operation] type variable or `object` that stands for a generator or an `Iterable` is not supported");
}

#[test]
fn rejects_type_variables_that_stand_for_values_without_a_representation() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable, Iterable, Iterator
        from typing import TypeVar

        T = TypeVar('T')
        F = TypeVar('F', bound=Callable[[], int])
        I = TypeVar('I', bound=Iterable[int])


        def constant(x: T) -> int:
            return 3


        def increment(n: int) -> int:
            return n + 1


        def called(f: F) -> int:
            return 1


        def pass_on(f: Callable[[int], int]) -> int:
            return constant(f)


        def iterable(xs: I) -> None:
            for x in xs:
                print(x)


        def identity(x: T) -> T:
            return x


        def two(f: Callable[[T], int], x: T) -> int:
            return f(x)


        def use(g: Callable[[str], int]) -> int:
            return g('abc')


        def total(xs: Iterator[int]) -> int:
            return max(xs)


        constant(increment)
        constant(lambda: 3)
        constant(len)
        constant(int)
        constant(x=range(3))
        constant({'a': 1}.items())
        called(lambda: 1)
        iterable([1, 2])
        for n in identity(range(3)):
            print(n)
        print(len(identity(x={'a': 1}.keys())))
        print(two(use, len))
        print(two(total, (n for n in [1])))
        print(two(lambda xs: total(xs), (n for n in [1])))
    "}), @r#"
    input.py:25:18: error[unsupported-type] `I` has type I@iterable
    input.py:49:10: error[unsupported-operation] type variable or `object` that stands for a class, a generator, a `range` or a dict view is not supported
    input.py:50:12: error[unsupported-operation] type variable or `object` that stands for a class, a generator, a `range` or a dict view is not supported
    input.py:51:10: error[unsupported-operation] type variable or `object` that stands for a class, a generator, a `range` or a dict view is not supported
    input.py:54:10: error[unsupported-type] `identity(range(3))` has type range
    input.py:56:11: error[unsupported-type] `identity(x={'a': 1}.keys())` has type dict_keys[Literal["a"], Literal[1]]
    input.py:58:11: error[unsupported-operation] type variable or `object` that stands for a class, a generator, a `range` or a dict view is not supported
    input.py:59:11: error[unsupported-operation] type variable or `object` that stands for a class, a generator, a `range` or a dict view is not supported
    "#);
}

#[test]
fn rejects_tests_that_type_checking_wrongly_proves_false() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import TypeVar

        T = TypeVar('T')


        def number(x: T) -> int:
            if isinstance(x, bool):
                return 1
            if isinstance(x, int):
                return 2
            return 3


        def optional(x: T | None) -> int:
            if x == 1:
                return 1
            return 2 if isinstance(x, (int, str)) else 3


        print(number(3), optional(False))
    "}), @"
    input.py:9:19: error[unsupported-syntax] `isinstance` test of a type variable after a test that excludes `bool` or a literal is not supported
    input.py:17:28: error[unsupported-syntax] `isinstance` test of a type variable after a test that excludes `bool` or a literal is not supported
    input.py:17:32: error[unsupported-operation] this builtin as a value that a variable or a container holds is not supported yet
    ");
}

#[test]
fn object_annotations_accept_any_value() {
    differential::compare(include_str!("../fixtures/any_object.py"));
}

#[test]
fn objects_that_no_tagged_value_holds() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        def show(value: object) -> str:
            return str(value)


        def one() -> int:
            return 1


        print(show(one), show(i for i in range(3)), show(range(3)))
        print({show: 1})
    "}), @"
    input.py:9:23: error[unsupported-operation] type variable or `object` that stands for a generator or an `Iterable` is not supported
    input.py:9:50: error[unsupported-operation] type variable or `object` that stands for a class, a generator, a `range` or a dict view is not supported
    ");
}

#[test]
fn items_of_a_container_that_a_test_finds() {
    differential::compare(indoc! {r#"
        def show(x: object) -> None:
            if isinstance(x, list):
                for item in x:
                    print("item", item)
            elif isinstance(x, dict):
                for key, value in x.items():
                    print(key, value)
            elif isinstance(x, tuple):
                print([item == 1 for item in x])


        show([1, "a"])
        show({"k": [2]})
        show((1, 2))
        show(3)
    "#});
}
