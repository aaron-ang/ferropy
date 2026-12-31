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
    input.py:27:7: error[unsupported-operation] passing an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:29:7: error[unsupported-operation] passing an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:30:13: error[unsupported-operation] passing an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:31:9: error[unsupported-operation] passing an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:33:15: error[unsupported-operation] passing an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
    input.py:35:13: error[unsupported-operation] passing an iterator, an `Iterable`, a `range` or a dict view to `*args`, to `**kwargs` or after a starred argument is not supported yet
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
        from typing import Any, TypeVar

        T = TypeVar('T')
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
    input.py:9:11: error[unsupported-type] `T` has type TypeVar
    input.py:13:16: error[dynamic-type] `D` has type D@dynamic
    input.py:13:22: error[dynamic-type] `D` has type D@dynamic
    input.py:18:12: error[unsupported-union] `a` has type variable type C@add where it needs one type
    input.py:18:16: error[unsupported-union] `b` has type variable type C@add where it needs one type
    input.py:22:13: error[unhashable-type] `x` has type T@distinct, which is not provably hashable
    input.py:25:16: error[invalid-argument-type] Argument to function `identity` is incorrect: Expected `def identity(x: Never) -> Never`, found `def identity(x: def identity(x: Never) -> Never) -> def identity(x: Never) -> Never`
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


        def variadic[*Ts](x: int) -> int:
            return x
    "}), @"
    input.py:6:9: error[unsupported-syntax] type variable or alias declared in a block, a class or a function is not supported
    input.py:15:5: error[unsupported-syntax] type variable or alias declared in a block, a class or a function is not supported
    input.py:19:5: error[unsupported-syntax] deleting the function, import, type variable or type alias `V` is not supported
    input.py:22:5: error[unsupported-syntax] `TypeVarTuple` type parameter is not supported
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
    input.py:9:19: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:17:28: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    ");
}

#[test]
fn rejects_tests_for_a_class_after_its_subclass() {
    insta::assert_snapshot!(differential::rejected(include_str!(
        "../fixtures/type_variable_tests_rejected.py"
    )), @"
    input.py:34:19: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:41:23: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:48:59: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:52:48: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:60:38: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:66:30: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:72:30: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:78:30: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:84:40: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:90:39: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:97:38: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    ");
}

#[test]
fn rejects_tests_for_an_exception_after_a_group_and_for_an_alias() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from typing import TypeVar

        T = TypeVar('T')
        Number = int


        def group(x: T) -> bool:
            return not isinstance(x, ExceptionGroup) and isinstance(x, Exception)


        def number(x: T) -> bool:
            return not isinstance(x, bool) and isinstance(x, Number)


        print(group(ValueError()), number(3))
    "}), @"
    input.py:8:61: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    input.py:12:51: error[unsupported-syntax] `isinstance` test of a type variable or `Self` after a test that excludes a subclass or a literal is not supported
    ");
}

#[test]
fn tests_of_type_variables_for_unrelated_classes() {
    differential::compare(include_str!("../fixtures/type_variable_tests.py"));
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

#[test]
fn generic_classes() {
    differential::compare(include_str!("../fixtures/generic_classes.py"));
}

#[test]
fn generic_classes_compare_their_items() {
    differential::compare(include_str!("../fixtures/generic_class_equality.py"));
}

#[test]
fn classes_inherit_from_generic_classes() {
    differential::compare(include_str!("../fixtures/generic_class_inheritance.py"));
}

#[test]
fn overrides_take_the_type_that_their_class_gives_a_variable() {
    differential::compare(include_str!("../fixtures/generic_class_overrides.py"));
}

#[test]
fn subclasses_assign_and_compare_attributes_of_a_type_variable() {
    differential::compare(include_str!("../fixtures/generic_class_attributes.py"));
}

#[test]
fn generic_classes_that_iterate() {
    differential::compare(include_str!("../fixtures/generic_class_iteration.py"));
}

#[test]
fn generic_classes_with_operators_and_items() {
    differential::compare(include_str!("../fixtures/generic_class_operators.py"));
}

#[test]
fn rejects_a_reflected_operator_that_returns_a_type_variable_of_a_subclass() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import Generic, TypeVar

        T = TypeVar("T")


        class A:
            def __add__(self, other: "A") -> int:
                return 1


        class B(A, Generic[T]):
            def __init__(self, x: T) -> None:
                self.x = x

            def __radd__(self, other: A) -> T:
                return self.x


        def add(a: A, b: A) -> int:
            return a + b


        print(add(A(), B("s")))
    "#}), @"input.py:20:12: error[unsupported-syntax] a `+` that can call `B.__radd__` and get a type that the expression does not have is not supported");
}

#[test]
fn classes_with_type_parameter_lists() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        class Stack[T]:
            def __init__(self) -> None:
                self.items: list[T] = []

            def push(self, item: T) -> None:
                self.items.append(item)

            def pop(self) -> T:
                return self.items.pop()

            def peek(self) -> T | None:
                return self.items[-1] if self.items else None

            @property
            def size(self) -> int:
                return len(self.items)

            @classmethod
            def make(cls) -> "Stack[T]":
                return cls()


        s = Stack[int]()
        s.push(1)
        s.push(2)
        print(s.pop() + 1, s.peek(), s.size)
        t: Stack[str] = Stack()
        print(t.peek())
        u = Stack[str].make()
        u.push("x")
        print(u.pop() + "y")


        class Cache[K, V]:
            hits: int = 0

            def __init__(self, size: int) -> None:
                self.data: dict[K, V] = {}
                self.size = size

            def put(self, k: K, v: V) -> None:
                self.data[k] = v

            def get(self, k: K, default: V) -> V:
                if k in self.data:
                    self.hits += 1
                    return self.data[k]
                return default

            def convert[W](self, k: K, w: W) -> tuple[V, W]:
                return self.data[k], w

            def __eq__(self, other: object) -> bool:
                return isinstance(other, Cache) and self.data == other.data


        c = Cache[str, int](3)
        c.put("a", 1)
        print(c.get("a", 0) + 1, c.get("b", 5), c.hits)
        print(c.convert("a", "z"), c == Cache[str, int](3), Cache[int, int](1) == Cache[str, int](2))
        type C2 = Cache[str, float]
        d: C2 = Cache(1)
        d.put("q", 2)
        print(d.get("q", 0.5) / 4)
        try:
            c.convert("zz", 1)
        except KeyError as e:
            print("KeyError", e)
    "#},
    );
}

#[test]
fn type_parameters_as_type_arguments() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        class Box[T]:
            def __init__(self, x: T) -> None:
                self.x = x


        class Sub[T](Box[T]):
            pass


        class SubL[T](Box[list[T]]):
            pass


        def f[T](x: T) -> Box[T]:
            return Box[T](x)


        def g[T](x: T) -> Box[list[T]]:
            return Box[list[T]]([x])


        print(Sub(1).x, f(2).x, SubL([1]).x, g("a").x)


        class Pair[A, B](Box[B]):
            d: B

            def set(self, a: A, b: B) -> None:
                self.x = b
                self.d = b


        class P2(Pair[int, str]):
            d = "k"

            def go(self) -> None:
                self.x = "s"


        class Other:
            def __init__(self) -> None:
                self.x = "o"


        class Both(Box[str], Other):
            pass


        p = P2("a")
        print(p.d)
        p.set(1, "b")
        p.go()
        print(p.x, p.d)
        print(Both("z").x)
    "#},
    );
}

#[test]
fn rejects_overriding_attributes_of_a_type_variable_with_another_type() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import Generic, TypeVar

        T = TypeVar("T")
        U = TypeVar("U")


        class Box(Generic[T]):
            def __init__(self, x: T) -> None:
                self.x = x
                self.items = [x]


        class Bad(Box[int]):
            def reset(self) -> None:
                self.x = "a"


        class Bad2(Box[U]):
            def reset(self) -> None:
                self.x = 1


        class Items(Box[int]):
            def reset(self) -> None:
                self.items = ["a"]


        class Mid(Box[list[U]]):
            pass


        class Low(Mid[int]):
            def reset(self) -> None:
                self.x = [1]


        def f(b: Box[int]) -> int:
            return b.x


        print(f(Bad(1)))
    "#}), @"
    input.py:15:9: error[unsupported-syntax] overriding `x` of the generic class `Box` with a value that can have another type is not supported
    input.py:20:9: error[unsupported-syntax] overriding `x` of the generic class `Box` with a value that can have another type is not supported
    input.py:25:9: error[unsupported-syntax] overriding `items` of the generic class `Box` with a value that can have another type is not supported
    input.py:34:9: error[unsupported-syntax] overriding `x` of the generic class `Box` with a value that can have another type is not supported
    ");
}

// ty gives an object that `except` finds unknown type arguments.
#[test]
fn rejects_attributes_of_a_caught_generic_exception() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import Generic, TypeVar

        T = TypeVar("T")


        class Err(Exception, Generic[T]):
            def __init__(self, v: T) -> None:
                super().__init__(v)
                self.v = v


        try:
            raise Err(3)
        except Err as e:
            print(e.v)
    "#}), @"input.py:15:11: error[unsupported-type] `e.v` has type Unknown");
}

#[test]
fn generic_exception_classes() {
    differential::compare_error(indoc! {r#"
        from typing import Generic, TypeVar

        T = TypeVar("T")


        class Err(Exception, Generic[T]):
            def __init__(self, v: T) -> None:
                super().__init__(v)
                self.v = v


        class Sub(Err[int]):
            pass


        class Plain(Exception, Generic[T]):
            pass


        try:
            raise Err[int](3)
        except Err as e:
            print(e, e.args)
        try:
            raise Sub(4)
        except Err as e:
            print(repr(e))
        try:
            raise Plain[str]("p")
        except Plain as e:
            print(repr(e), e.args)
        raise Sub(9)
    "#});
}

#[test]
fn generic_classes_of_other_modules() {
    differential::compare_since(
        "3.12",
        [
            (
                "input.py",
                indoc! {r#"
                import g_lib
                from g_lib import Node, make

                n = make(1)
                m = g_lib.Node[str]("a", None)
                print(n.value + 1, m.value + "b", n.next is None)


                class Sub(g_lib.Node[int]):
                    pass


                s = Sub(1, Node(2, None))
                following = s.next
                if following is not None:
                    print(following.value + 1)
                k: "Node[int] | None" = Node(1, Node(2, Node(3, None)))
                while k is not None:
                    print(k.value)
                    k = k.next
            "#},
            ),
            (
                "g_lib.py",
                indoc! {r#"
                from __future__ import annotations


                class Node[V]:
                    __slots__ = ("next", "value")

                    def __init__(self, value: V, next: Node[V] | None) -> None:
                        self.value = value
                        self.next = next


                def make[W](v: W) -> Node[W]:
                    return Node(v, None)
            "#},
            ),
        ],
    );
}

// Python reads the type arguments before it evaluates those of the call.
#[test]
fn type_arguments_are_read_before_call_arguments() {
    differential::compare([
        (
            "input.py",
            indoc! {r#"
            from typing import Generic, TypeVar


            def say(x: int) -> int:
                print("say", x)
                return x


            T = TypeVar("T")


            class Box(Generic[T]):
                def __init__(self, item: T) -> None:
                    self.item = item


            def late(n: int) -> None:
                import g_cyc
                if n and Box[g_cyc.Later](g_cyc.Later()).item.n:
                    print("built")
                print(say(2) + Box[g_cyc.Later](g_cyc.Later()).item.n)


            late(0)
            late(1)
        "#},
        ),
        ("g_cyc.py", "class Later:\n    n = 3\n"),
    ]);
}

#[test]
fn rejects_generic_classes_used_as_values() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import Generic, TypeVar

        T = TypeVar("T")


        class Box(Generic[T]):
            n = 1

            def __init__(self, item: T) -> None:
                self.item = item

            @classmethod
            def _make(cls) -> int:
                return 1


        def size() -> int:
            return 1


        class Bad(Box[size()]):
            pass


        X = Box[int]
        print(Box[int], X(1))
        print(isinstance(1, Box[int]))
        print(Box[int].n, Box[int]._make(), Box.__parameters__)
        Box[int].n = 2
        try:
            print(Box[size()](1))
        except Box[int]:
            pass
    "#}), @"
    input.py:21:15: error[invalid-type-form] Function calls are not allowed in type expressions
    input.py:21:15: error[unsupported-syntax] a type argument that runs code is not supported
    input.py:26:7: error[unsupported-type] `Box[int]` is an alias object of a class, which is not a value yet
    input.py:26:17: error[unsupported-syntax] a type alias used as a value is not supported
    input.py:27:21: error[unsupported-type] `Box[int]` is an alias object of a class, which is not a value yet
    input.py:28:7: error[unsupported-syntax] attribute `n` of a class with type arguments is not supported
    input.py:28:19: error[unsupported-syntax] attribute `_make` of a class with type arguments is not supported
    input.py:28:37: error[missing-attribute] Class `Box` has no attribute `__parameters__`
    input.py:28:37: error[unsupported-syntax] attribute `__parameters__` is not supported yet
    input.py:29:1: error[unsupported-syntax] attribute `n` of a class with type arguments is not supported
    input.py:31:15: error[invalid-type-form] Function calls are not allowed in type expressions
    input.py:31:15: error[unsupported-syntax] a type argument that runs code is not supported
    input.py:32:8: error[invalid-exception-caught] Invalid object caught in an exception handler: Object has type `<class 'Box[int]'>`
    ");
}

#[test]
fn rejects_type_variable_tuples_of_classes() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import Generic
        from typing_extensions import TypeVarTuple, Unpack

        Ts = TypeVarTuple("Ts")


        class B(Generic[Unpack[Ts]]):
            pass


        class D[*Us]:
            pass
    "#}), @r#"
    input.py:2:6: error[unsupported-syntax] importing `typing_extensions` from outside the source root is not supported yet
    input.py:4:6: error[unsupported-type] `TypeVarTuple("Ts")` has type TypeVarTuple
    input.py:7:9: error[unsupported-syntax] `TypeVarTuple` type parameter is not supported
    input.py:11:7: error[unsupported-syntax] `TypeVarTuple` type parameter is not supported
    "#);
}

#[test]
fn rejects_operators_whose_first_method_does_not_take_the_operand() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        from typing import Generic, TypeVar

        T = TypeVar("T")


        class Box(Generic[T]):
            def __init__(self, v: T) -> None:
                self.v = v

            def __add__(self, o: T) -> T:
                return o

            def __lt__(self, o: T) -> bool:
                return False


        class Ints(Box[int]):
            def __lt__(self, o: int) -> bool:
                return True


        class C:
            def __radd__(self, o: Box[int]) -> int:
                return 7

            def __gt__(self, o: Box[int]) -> bool:
                return False


        def less(b: Box[int]) -> bool:
            return b < C()


        print(Box(1) + C())
        print(less(Ints(1)))
    "#}), @"
    input.py:31:12: error[unsupported-syntax] a `<` that can call `Ints.__lt__` with a type that it does not accept is not supported
    input.py:34:7: error[unsupported-syntax] a `+` that can call `Box.__add__` and get a type that the expression does not have is not supported
    ");
}

#[test]
fn param_specs_declared_at_module_level_forward_their_arguments() {
    differential::compare(indoc! {r#"
        from typing import Callable, ParamSpec, TypeVar

        P = ParamSpec("P")
        R = TypeVar("R")


        def add(x: int, y: int = 2) -> int:
            return x + y


        def call(f: Callable[P, R], *args: P.args, **kwargs: P.kwargs) -> R:
            return f(*args, **kwargs)


        print(call(add, 1, y=2), call(add, 3), call(add, x=4, y=5))
    "#});
}

#[test]
fn param_specs_as_type_parameters_forward_their_arguments() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        from collections.abc import Callable
        from typing import Concatenate


        def call[**P, R](f: Callable[P, R], *args: P.args, **kwargs: P.kwargs) -> R:
            return f(*args, **kwargs)


        def prefixed[**P, R](f: Callable[Concatenate[str, P], R]) -> Callable[P, R]:
            def inner(*args: P.args, **kwargs: P.kwargs) -> R:
                return f("pre", *args, **kwargs)

            return inner


        def show(p: str, x: int, *, loud: bool = False) -> str:
            return f"{p}{x}{loud}"


        def add(x: int, y: int = 2) -> int:
            return x + y


        print(call(add, 1, y=2), call(add, x=3), prefixed(show)(4, loud=True))
    "#},
    );
}

#[test]
fn param_spec_type_aliases_name_callables_of_any_parameters() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        from collections.abc import Callable


        type Handler[**Q] = Callable[Q, str]


        def handle[**Q](h: Handler[Q]) -> Handler[Q]:
            return h


        def greet(name: str, punct: str = "!") -> str:
            return "hi " + name + punct


        print(handle(greet)("bo"), handle(greet)(name="al", punct="?"))
    "#},
    );
}

#[test]
fn param_spec_arguments_reach_nested_functions_and_factories() {
    differential::compare_since(
        "3.12",
        indoc! {r#"
        from collections.abc import Callable
        from typing import ParamSpec, TypeVar

        P = ParamSpec("P")
        R = TypeVar("R")


        def outer[**P](*args: P.args, **kwargs: P.kwargs) -> str:
            def inner() -> str:
                return f"{len(args)}:{sorted(kwargs)}"

            return inner()


        def retry(attempts: int = 2) -> Callable[[Callable[P, R]], Callable[P, R]]:
            def wrap(f: Callable[P, R]) -> Callable[P, R]:
                def run(*args: P.args, **kwargs: P.kwargs) -> R:
                    result = f(*args, **kwargs)
                    for _ in range(attempts - 1):
                        result = f(*args, **kwargs)
                    return result

                return run

            return wrap


        @retry(attempts=3)
        def scale(value: int, factor: int = 2) -> int:
            print("scale", value, factor)
            return value * factor


        print(outer(1, 2, a=3), scale(4), scale(value=5, factor=3), scale(6))
    "#},
    );
}

#[test]
fn param_spec_classes() {
    differential::compare(include_str!("../fixtures/param_spec_classes.py"));
}

#[test]
fn overrides_take_forwarded_and_unpacked_arguments() {
    differential::compare(include_str!("../fixtures/param_spec_overrides.py"));
}

#[test]
fn param_specs_of_another_module_forward_their_arguments() {
    differential::compare([
        (
            "names.py",
            indoc! {r#"
                from typing import ParamSpec

                P = ParamSpec("P")
            "#},
        ),
        (
            "input.py",
            indoc! {"
                from collections.abc import Callable

                from names import P


                def same(f: Callable[P, int]) -> Callable[P, int]:
                    return f


                def double(x: int) -> int:
                    return x * 2


                print(same(double)(x=2))
            "},
        ),
    ]);
}

#[test]
fn param_spec_classes_with_type_parameters() {
    differential::compare_since(
        "3.12",
        include_str!("../fixtures/param_spec_class_parameters.py"),
    );
}
