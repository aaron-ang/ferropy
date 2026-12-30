use indoc::indoc;

use crate::{
    differential,
    support::{self, Program},
};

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
    "}), @"input.py:1:7: error[unsupported-syntax] the exception class `KeyboardInterrupt` as a value is not supported");
}

#[test]
fn rejects_subscripted_classes_as_values() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        print(list[int])
    "}), @"input.py:1:7: error[unsupported-type] `list[int]` is an alias object of a class, which is not a value yet");
}

#[test]
fn rejects_subscripted_classes_where_a_class_is_expected() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        X = list[int]


        def pick(kind: type[list[int]]) -> None:
            print(kind)


        kinds: list[type[list[int]]] = [list[int]]
        pick(list[int])
        pick(X)
    "}), @"
    input.py:8:33: error[unsupported-type] `list[int]` is an alias object of a class, which is not a value yet
    input.py:9:6: error[unsupported-type] `list[int]` is an alias object of a class, which is not a value yet
    input.py:10:6: error[unsupported-syntax] a type alias used as a value is not supported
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
        make = type
        make("A", (), {})
    "#}), @r#"
    input.py:5:7: error[unsupported-type] `type(f)` has type <class 'FunctionType'>
    input.py:5:7: error[unsupported-syntax] attribute access is not supported yet
    input.py:6:7: error[unsupported-syntax] creating a class with `type` is not supported
    input.py:6:7: error[unsupported-type] `type("A", (), {})` has type <class 'A'>
    input.py:6:7: error[unsupported-syntax] attribute access is not supported yet
    input.py:8:1: error[unsupported-syntax] creating a class with `type` is not supported
    input.py:8:1: error[unsupported-type] `make("A", (), {})` has type <class 'A'>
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

#[test]
fn held_classes_make_objects() {
    differential::compare(include_str!("../fixtures/class_value_calls.py"));
}

#[test]
fn held_classes_give_their_attributes() {
    differential::compare(include_str!("../fixtures/class_value_attributes.py"));
}

#[test]
fn held_classes_run_their_methods() {
    differential::compare(include_str!("../fixtures/class_value_methods.py"));
}

#[test]
fn class_tests_take_held_classes() {
    differential::compare(include_str!("../fixtures/class_value_tests.py"));
}

#[test]
fn containers_attributes_and_closures_hold_classes() {
    differential::compare(include_str!("../fixtures/class_value_storage.py"));
}

#[test]
fn names_of_generic_classes_are_classes() {
    differential::compare(include_str!("../fixtures/class_value_generics.py"));
}

#[test]
fn sequences_hold_classes() {
    differential::compare(include_str!("../fixtures/class_value_sequences.py"));
}

#[test]
fn held_text_classes_look_codecs_up_when_they_need_them() {
    differential::compare(include_str!("../fixtures/class_value_codecs.py"));
}

#[test]
fn raise_reads_held_classes_before_it_calls_them() {
    differential::compare(include_str!("../fixtures/class_value_raises.py"));
}

#[test]
fn comparisons_give_classes_to_methods_that_call_them() {
    differential::compare(include_str!("../fixtures/class_value_comparisons.py"));
}

// The program has no other method that a comparison calls, which would hide
// a missing constructor.
#[test]
fn ordering_gives_classes_to_methods_that_call_them() {
    differential::compare(indoc! {r"
        class A:
            pass


        class Less:
            def __lt__(self, k: type[A]) -> bool:
                return isinstance(k(), A)


        print(Less() < A, A > Less())
    "});
}

// A class whose `__init__` takes a generator has no constructor from values.
#[test]
fn ordering_lists_gives_classes_to_equality_methods() {
    differential::compare(indoc! {r#"
        from typing import Any


        class A:
            pass


        class B:
            pass


        class Eq:
            def __eq__(self, k: object) -> bool:
                if k is A:
                    print("A", isinstance(k(), A))
                if k is B:
                    print("B", isinstance(k(), B))
                return True


        def less(xs: list[Any]) -> bool:
            return [A] < xs


        def more(xs: list[Any]) -> bool:
            return xs >= [B]


        print(less([Eq(), 1]), more([Eq()]))
    "#});
}

#[test]
fn membership_ignores_ordering_methods() {
    differential::compare(indoc! {r"
        from collections.abc import Iterator


        class Reader:
            def __init__(self, lines: Iterator[str]) -> None:
                self.first = next(lines)


        class Less:
            def __lt__(self, other: object) -> bool:
                return True


        kinds: list[type] = [Less]
        print(Reader in kinds, Less in kinds, Less() < Less())
    "});
}

#[test]
fn classes_hold_exception_classes() {
    differential::compare(include_str!(
        "../fixtures/class_value_exceptions_in_classes.py"
    ));
}

#[test]
fn a_held_type_gives_classes_to_call() {
    differential::compare(include_str!("../fixtures/class_value_types.py"));
}

#[test]
fn a_held_dict_reads_mappings_and_pairs() {
    differential::compare(include_str!("../fixtures/class_value_mappings.py"));
}

#[test]
fn variables_named_cls_hide_the_class_of_the_method() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class A:
            @classmethod
            def build(cls, kinds: "list[type[A]]") -> "list[A]":
                return [cls() for cls in kinds] + [cls()]

            @classmethod
            def call(cls, kinds: "list[type[A]]") -> "list[A]":
                make: "Callable[[type[A]], A]" = lambda cls: cls()
                return [make(kind) for kind in kinds] + [cls()]

            @classmethod
            def lazy(cls, kinds: "list[type[A]]") -> list[str]:
                return list(cls.__name__ for cls in kinds) + [cls.__name__]


        class B(A):
            pass


        print([type(a).__name__ for a in A.build([B]) + B.build([A])])
        print([type(a).__name__ for a in A.call([B]) + B.call([A])])
        print(A.lazy([B]), B.lazy([A]))
    "#});
}

#[test]
fn a_method_that_reassigns_cls_starts_with_its_class() {
    differential::compare(include_str!("../fixtures/class_value_reassigned_cls.py"));
}

#[test]
fn a_reassigned_cls_makes_its_class_only_where_it_can_be_read() {
    differential::compare(indoc! {r#"
        from collections.abc import Iterator


        class Reader:
            def __init__(self, items: Iterator[int]) -> None:
                self.total = sum(items)

            @classmethod
            def answer(cls) -> int:
                cls = 3
                return cls


        class A:
            @classmethod
            def spin(cls, other: "type[A]") -> list[str]:
                names: list[str] = []
                while len(names) < 3:
                    names.append(type(cls()).__name__)
                    cls = other
                return names

            @classmethod
            def pick(cls, other: "type[A]", replace: bool) -> "A":
                if replace:
                    cls = other
                return cls()


        class B(A):
            pass


        class C(A):
            pass


        print(C.spin(B), type(B.pick(A, False)).__name__)
        print(Reader.answer())
        for cls in [B, C]:
            print(cls.__name__)
    "#});
}

// Python reads the full-width letter as `c`.
#[test]
fn a_reassigned_cls_can_have_another_spelling() {
    differential::compare(indoc! {r#"
        class A:
            @classmethod
            def make(ｃls, other: "type[A]", flag: bool) -> "A":
                if flag:
                    cls = other
                return cls()


        class B(A):
            pass


        print(type(B.make(A, False)).__name__)
    "#});
}

#[test]
fn a_class_named_cls_is_not_the_class_of_a_method() {
    differential::compare(indoc! {r"
        class cls:
            pass


        class C:
            @classmethod
            def f(cls) -> str:
                return cls.__name__

            kind = cls


        print(C.f(), C.kind is cls, isinstance(1, cls), isinstance(cls(), cls))
        print([cls] == [C.kind])
    "});
}

#[test]
fn variables_and_classes_named_self_are_not_the_object() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable


        class self:
            pass


        class A:
            def __init__(self, n: int) -> None:
                self.n = n

            def names(self, others: "list[A]") -> list[int]:
                return [self.n for self in others] + [self.n]

            def picks(self, others: "list[A]") -> list[int]:
                key: Callable[[A], int] = lambda self: self.n
                return [key(o) for o in others] + [self.n]


        print(A(1).names([A(2)]), A(1).picks([A(3)]))
        print(isinstance(A(1), self), [self] == [self])
    "#});
}

#[test]
fn aliases_of_built_in_classes_take_keywords_and_unpacked_arguments() {
    differential::compare(indoc! {r#"
        D = dict
        T = tuple
        N = int
        pairs = [("a", 1)]
        named = {"b": 2}
        print(D(a=1), D(pairs, **named), D(*[pairs]), T(*[[1, 2]]), N(*["12"]), N("ff", base=16))
    "#});
}

#[test]
fn a_held_dict_calls_only_the_keys_methods_of_its_argument() {
    differential::compare(include_str!(
        "../fixtures/class_value_mapping_signatures.py"
    ));
}

support::per_release!(a_held_dict_refuses_keys_that_are_not_a_method);

fn a_held_dict_refuses_keys_that_are_not_a_method(python: &str) {
    differential::native_fails(
        indoc! {"
            from collections.abc import Callable, Iterator


            class Pairs:
                def __init__(self) -> None:
                    self.keys = 1

                def __iter__(self) -> Iterator[tuple[str, int]]:
                    yield ('p', 1)


            def held(make: Callable[..., object]) -> None:
                print(make(Pairs()))


            held(dict)
        "},
        python,
        "NotImplementedError: a dict from a 'Pairs' object, whose `keys` is not a method, is not supported",
    );
}

#[test]
fn exceptions_through_held_classes() {
    differential::compare(include_str!("../fixtures/class_value_exceptions.py"));
}

#[test]
fn built_in_exceptions_through_held_classes_and_aliases() {
    differential::compare(include_str!("../fixtures/class_value_exception_kinds.py"));
}

#[test]
fn modules_share_held_classes() {
    differential::compare(Program::fixture("class_value_modules", "input.py"));
}

#[test]
fn classes_stand_for_functions() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable

        conv: Callable[[str], int] = int
        print(conv("3"))
        table: dict[str, Callable[[str], int]] = {"a": int, "b": len}
        print(table["b"]("xyz"))


        def use(f: Callable[[str], int]) -> int:
            return f("5")


        def read(table: dict[str, Callable[[str], int]]) -> None:
            print(table["a"]("4"), use(table["a"]))


        print(use(int))
        read(table)
        g: Callable[[int], str] | None = str
        if g is not None:
            print(g(3))
        xs: list[Callable[[int], str]] = [str, repr]
        print([x(3) for x in xs])
    "#});
}

#[test]
fn generic_classes_store_container_classes_as_factories() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable
        from typing import Generic, TypeVar

        K = TypeVar("K")
        V = TypeVar("V")


        class Box(Generic[V]):
            def __init__(self, factory: Callable[[], V]) -> None:
                self.factory = factory


        class Table(Generic[K, V]):
            def __init__(self, factory: Callable[[], V], /) -> None:
                self.data: dict[K, V] = {}
                self.factory = factory

            def get(self, key: K) -> V:
                if key not in self.data:
                    self.data[key] = self.factory()
                return self.data[key]


        names: Box[set[str]] = Box(set)
        items: Box[list[str]] = Box(list)
        counts: Box[dict[str, int]] = Box(dict)
        print(len(names.factory()), items.factory(), counts.factory())

        first = items.factory()
        first.append("a")
        print(first, items.factory())

        groups: Table[int, set[str]] = Table(set)
        groups.get(1).add("x")
        groups.get(1).add("y")
        groups.get(2).add("z")
        print(sorted(groups.get(1)), sorted(groups.get(2)), len(groups.data))
    "#});
}

#[test]
fn a_class_that_returns_a_bool_gives_an_int() {
    differential::compare(indoc! {r"
        from collections.abc import Callable
        def call(f: Callable[[object], int]) -> int:
            return f(3) + 1
        def call2(f: Callable[[object], float]) -> float:
            return f(3)
        def same(a: object) -> bool:
            return a == 3
        print(call(bool), call(same), call2(same))
        fs: list[Callable[[object], int]] = [bool, same]
        print([f(3) for f in fs], fs[0](0))
        total: int = fs[0](5)
        print(total, total + 1, [total])
    "});
}

#[test]
fn patterns_match_aliases_of_built_in_classes() {
    differential::compare(indoc! {r#"
        N = int
        Err = ValueError


        def f(v: object) -> str:
            match v:
                case bool():
                    return "bool"
                case N(n):
                    return "int" + str(n)
                case Err(args=(1,)):
                    return "err1"
                case Err():
                    return "err"
                case type():
                    return "cls"
                case object():
                    return "any"


        print(f(True), f(3), f(ValueError(1)), f(ValueError(2)), f(int), f("x"))
    "#});
}

#[test]
fn rejects_uses_of_held_classes_without_a_translation() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        class A:
            count: int = 0

            def name(self) -> str:
                return "a"

            @classmethod
            def make(cls) -> "A":
                return cls()


        class B(A):
            def name(self) -> str:
                return "b"


        class C(A):
            pass


        def use(kind: type[A], a: A) -> None:
            print(kind.name(a))
            kind.count = 3
            print(kind.__mro__)
            make = kind.make


        def generic[T: A](kind: type[T]) -> int:
            return kind.count
    "#}), @"
    input.py:22:11: error[unsupported-syntax] calling `name`, which subclasses override, through a class that a value holds is not supported
    input.py:23:5: error[unsupported-syntax] assigning attribute `count` of a class that can inherit it is not supported yet
    input.py:24:11: error[unsupported-syntax] attribute `__mro__` of a class that a value holds is not supported yet
    input.py:29:12: error[unsupported-syntax] attribute `count` of a class that a value holds is not supported yet
    ");
}

#[test]
fn rejects_attributes_of_held_built_in_classes() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        def show(number: type[int], error: type[ValueError]) -> None:
            print(number.from_bytes(b"a"), error.__doc__)
    "#}), @"
    input.py:2:11: error[unsupported-syntax] attribute `from_bytes` of a class that a value holds is not supported yet
    input.py:2:36: error[unsupported-syntax] attribute `__doc__` of a class that a value holds is not supported yet
    ");
}

#[test]
fn rejects_arguments_that_held_exceptions_keep_apart() {
    insta::assert_snapshot!(differential::rejected(indoc! {r#"
        Alias = OSError
        Alias(2, "x")


        class Own(OSError):
            pass


        def make(
            system: type[OSError],
            name: type[NameError],
            decode: type[UnicodeDecodeError],
            leave: type[SystemExit],
            own: type[Own],
        ) -> None:
            print(system(2, "x"), name("a", name="b"), decode("a", b"", 0, 1, "c"))
            print(leave(1, 2), own(1, 2))
    "#}), @"
    input.py:2:10: error[unsupported-syntax] creating `OSError` with several arguments is not supported yet
    input.py:16:21: error[unsupported-syntax] creating `OSError` with several arguments is not supported yet
    input.py:16:37: error[unsupported-syntax] keyword argument of a built-in exception is not supported yet
    input.py:16:48: error[unsupported-syntax] creating `UnicodeDecodeError` is not supported yet
    input.py:17:20: error[unsupported-syntax] creating `SystemExit` with several arguments is not supported yet
    input.py:17:31: error[unsupported-syntax] creating `Own` with several arguments is not supported yet
    ");
}

#[test]
fn rejects_a_class_that_takes_a_generator_as_a_value() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        from collections.abc import Generator


        class Reader:
            def __init__(self, items: Generator[int]) -> None:
                self.total = sum(items)


        kinds = [Reader]
        print(kinds)
    "}), @"input.py:9:10: error[unsupported-operation] the class `Reader`, whose `__init__` takes a generator, as a value is not supported yet");
}

#[test]
fn rejects_aliases_of_exceptions_that_the_runtime_lacks() {
    insta::assert_snapshot!(differential::rejected(indoc! {r"
        K = KeyboardInterrupt
        L = list[int]
        try:
            print(1)
        except K:
            pass
        print(isinstance(3, K))
        print(K)
        match 3:
            case K():
                pass
    "}), @"
    input.py:5:8: error[unsupported-syntax] matching an exception with `KeyboardInterrupt` is not supported
    input.py:7:21: error[unsupported-syntax] `isinstance` with `KeyboardInterrupt` is not supported
    input.py:8:7: error[unsupported-syntax] the exception class `KeyboardInterrupt` as a value is not supported
    input.py:10:10: error[unsupported-syntax] class pattern for `KeyboardInterrupt` is not supported
    ");
}

#[test]
fn annotations_admit_classes() {
    differential::compare(include_str!("../fixtures/class_value_annotations.py"));
}

#[test]
fn generators_yield_receive_and_throw_classes() {
    differential::compare(include_str!("../fixtures/class_value_generators.py"));
}

#[test]
fn raises_and_throws_make_the_exceptions_of_held_classes() {
    differential::compare(include_str!("../fixtures/class_value_raises.py"));
}
