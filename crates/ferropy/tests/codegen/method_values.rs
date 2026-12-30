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
fn decorated_methods_are_values() {
    differential::compare(include_str!("../fixtures/decorated_method_reads.py"));
}

#[test]
fn annotations_that_allow_a_callable_admit_methods() {
    differential::compare(include_str!("../fixtures/method_value_annotations.py"));
}

#[test]
fn builtins_call_methods_of_an_object() {
    differential::compare(include_str!("../fixtures/method_functions.py"));
}

#[test]
fn objects_with_call_stand_for_functions() {
    differential::compare(include_str!("../fixtures/callable_objects.py"));
}

#[test]
fn objects_of_generic_and_exception_classes_stand_for_functions() {
    differential::compare(include_str!("../fixtures/callable_objects_edges.py"));
}

#[test]
fn split_takes_a_separator_whose_type_is_not_known() {
    differential::compare(
        r#"
# The items of the inner `map` have no known type.
separators: dict[int, str] = {1: ","}
print(list(map("a,b c".split, map(separators.get, [1, 2]))))
popped = [",", "b", " "]
print(list(map("a,b c".split, map(popped.pop, [0, 0]))), popped)
"#,
    );
}

#[test]
fn an_expression_chooses_between_functions_and_objects() {
    differential::compare(include_str!("../fixtures/callable_choices.py"));
}

#[test]
fn methods_of_built_in_types_are_values() {
    differential::compare(include_str!("../fixtures/builtin_method_values.py"));
}

#[test]
fn held_methods_of_built_in_types_convert_objects() {
    differential::compare(include_str!("../fixtures/builtin_method_indices.py"));
}

#[test]
fn held_searches_of_bytes_convert_their_bounds() {
    differential::compare(include_str!("../fixtures/builtin_method_bounds.py"));
}

#[test]
fn held_methods_of_strings_check_their_arguments() {
    differential::compare(include_str!("../fixtures/builtin_method_strings.py"));
}

#[test]
fn held_methods_of_built_in_types_take_arguments_by_name() {
    differential::compare(include_str!("../fixtures/builtin_method_names.py"));
}

#[test]
fn held_methods_of_built_in_types_check_their_arguments() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        def attempt(f: Callable[..., object], *args: object, **named: object) -> None:
            try:
                f(*args, **named)
            except (TypeError, IndexError, ValueError, KeyError) as error:
                print(type(error).__name__)


        xs = [1]
        d = {"a": 1}
        attempt(xs.append)
        attempt(xs.append, 1, 2)
        attempt(xs.append, object=1)
        attempt(xs.insert, "a", 2)
        attempt(xs.remove, 5)
        attempt([].pop)
        attempt(d.pop, "b")
        attempt(d.get)
        attempt({1}.add, [])
        attempt({1}.update, 3)
        attempt(b"a".startswith, 1)
        print(xs, d)
    "#});
}

#[test]
fn rejects_methods_of_built_in_types_that_a_held_value_cannot_call() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        s = "a b"
        xs = [1]
        d = {"a": 1}
        encode = s.encode
        sort = xs.sort
        update = d.update
        keys = d.keys
        item = d.__getitem__
        formatted = s.format
        translate = s.translate
        digits = b"a".hex
        print(sorted(d, key=d.__getitem__))
    "#}), @r#"
    input.py:4:10: error[unsupported-operation] method `encode` of `Literal["a b"]` as a value that a variable or a container holds is not supported
    input.py:5:8: error[unsupported-operation] method `sort` of `list[int]` as a value that a variable or a container holds is not supported
    input.py:6:10: error[unsupported-operation] method `update` of `dict[str, int]` as a value that a variable or a container holds is not supported
    input.py:7:8: error[unsupported-operation] `dict.keys()` outside a `for` loop iterable is not supported
    input.py:8:8: error[unsupported-operation] method `__getitem__` of `dict[str, int]` is not supported
    input.py:9:13: error[unsupported-operation] method `format` of `Literal["a b"]` as a value that a variable or a container holds is not supported
    input.py:10:13: error[unsupported-operation] method `translate` of `Literal["a b"]` with these arguments is not supported
    input.py:11:10: error[unsupported-operation] method `hex` of `Literal[b"a"]` as a value that a variable or a container holds is not supported
    input.py:12:21: error[unsupported-operation] method `__getitem__` of `dict[str, int]` is not supported
    "#);
}

#[test]
fn rejects_an_object_whose_call_makes_a_generator_as_a_function() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable, Iterator


        class Count:
            def __call__(self, n: int) -> Iterator[int]:
                yield from range(n)


        print(list(Count()(3)))
        held: list[Callable[[int], int]] = [abs]
        print(held[0](-1))
    "}), @"
    input.py:5:9: error[unsupported-operation] a function that takes, reads or returns a generator as a value that a variable or a container holds is not supported yet
    ");
}

#[test]
fn rejects_an_object_whose_call_makes_a_coroutine_as_a_function() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        from collections.abc import Callable


        class Double:
            async def __call__(self, n: int) -> int:
                return n * 2


        def call(function: Callable[[int], object]) -> None:
            print(function(1) is None)


        call(Double())
        held: list[Callable[[int], int]] = [abs]
        print(held[0](-1))
    "}), @"
    input.py:5:15: error[unsupported-operation] an `async` function as a value is not supported yet
    input.py:13:6: error[unsupported-operation] an `async` function as a value is not supported yet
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
    "}), @"
    input.py:21:16: error[unsupported-syntax] method `ov` as a value is not supported yet
    input.py:25:5: error[unsupported-syntax] method `ov` as a value is not supported yet
    input.py:26:5: error[unsupported-syntax] method `ov` as a value is not supported yet
    input.py:27:5: error[unsupported-syntax] attribute `__add__` is not supported yet
    ");
}

#[test]
fn rejects_methods_that_super_or_a_class_body_reads() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        class A:
            def one(self, n: int) -> int:
                return n

            two = one


        class B(A):
            def go(self) -> object:
                return super().one


        print(A().two(1))
    "}), @"
    input.py:5:11: error[unsupported-operation] reading `one`, which this module does not define is not supported
    input.py:10:16: error[unsupported-syntax] method `one` as a value is not supported yet
    input.py:13:7: error[unsupported-syntax] reading `two`, which a class can set to a function, through an object is not supported yet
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

#[test]
fn held_set_methods_keep_what_they_consumed_before_an_error() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable, Iterator


        class Items:
            def __init__(self, items: list[int]) -> None:
                self.items = items

            def __iter__(self) -> Iterator[int]:
                print("iter", self.items)
                return iter(self.items)


        def attempt(f: Callable[..., object], *args: object) -> None:
            try:
                f(*args)
            except TypeError:
                print("TypeError")


        s = {1, 2, 3}
        attempt(s.update, [4], 5, [6])
        print(sorted(s))
        attempt(s.difference_update, [1], 5, [2])
        print(sorted(s))
        attempt(s.intersection_update, [2], 5)
        print(sorted(s))
        attempt(s.update, Items([7]), Items([8]), 9)
        print(sorted(s))
        empty: set[int] = set()
        attempt(empty.union, 1)
        attempt(empty.intersection, [], 1)
        attempt(empty.difference, 1)
    "#});
}

#[test]
fn methods_of_an_immutable_value_are_equal_for_the_same_value() {
    differential::compare(indoc! {r#"
        b = b"hello"
        same = b
        starts = b.startswith
        print(starts == b.startswith, starts == same.startswith)
        print(starts == b"world".startswith, len({starts, b.startswith}))
        n = 5
        print(n.conjugate == n.conjugate)
    "#});
}

#[test]
fn a_function_value_of_a_built_in_type_adds_nothing_to_classes_with_call() {
    let rust = differential::translation(indoc! {"
        class Count:
            def __call__(self, n: int) -> int:
                return n + 1


        xs: list[int] = []
        add = xs.append
        add(Count()(1))
        print(xs)
    "});
    assert!(!rust.contains("fn callable"), "{rust}");
}

#[test]
fn self_joined_with_a_subclass_stands_for_a_function() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class A:
            def __init__(self, n: int) -> None:
                self.n = n

            def name(self) -> str:
                return "A"

            def __call__(self, k: int) -> int:
                return self.n * k

            def use(self, again: bool) -> tuple[str, int]:
                a = self
                if again:
                    a = B(9)
                name = a.name
                times: Callable[[int], int] = a
                return name(), times(3)


        class B(A):
            def name(self) -> str:
                return "B"


        print(A(1).use(True), A(1).use(False), B(2).use(True), B(2).use(False))
    "#});
}
