use indoc::indoc;

use super::differential;

#[test]
fn setattr_hasattr_and_delattr() {
    differential::compare(include_str!("../fixtures/set_attributes.py"));
}

#[test]
fn setattr_of_an_object_of_a_subclass_or_a_generic_class() {
    differential::compare(include_str!("../fixtures/set_attributes_of_bases.py"));
}

#[test]
fn setattr_with_slots_properties_and_coroutines() {
    differential::compare(include_str!("../fixtures/set_attributes_of_slots.py"));
}

#[test]
fn setattr_of_a_literal_name_that_no_slot_holds() {
    differential::compare(indoc! {r#"
        class Slots:
            __slots__ = ("held",)


        slots = Slots()
        setattr(slots, "held", 1)
        try:
            setattr(slots, "other", 2)
        except AttributeError:
            print("no slot")
        print(hasattr(slots, "held"), hasattr(slots, "other"))
    "#});
}

#[test]
fn object_setattr_with_a_literal_name() {
    differential::compare(indoc! {r#"
        class Base:
            def __init__(self) -> None:
                self.a = 1
                self._b = 2

            @property
            def b(self) -> int:
                return self._b

            @b.setter
            def b(self, value: int) -> None:
                print("setter", value)
                self._b = value


        class Child(Base):
            pass


        class Slots:
            __slots__ = ("held",)


        def say(text: str) -> str:
            print(text)
            return text


        def change(value: Base) -> Base:
            object.__setattr__(value, "a", len(say("value")))
            object.__setattr__(value, "b", 7)
            object.__setattr__(value, "new", "n")
            return value


        for item in (Base(), Child()):
            print(change(item).a, item.b, hasattr(item, "new"))
        slots = Slots()
        object.__setattr__(slots, "held", 1)
        try:
            object.__setattr__(slots, "other", 2)
        except AttributeError:
            print("no slot")
        print(hasattr(slots, "held"))
    "#});
}

// CPython stores any value under any name.
#[test]
fn setattr_checks_the_value_and_the_name() {
    let program = indoc! {r#"
        class Counter:
            def __init__(self) -> None:
                self.count = 1
                self.sizes: list[int] = []

            def add(self) -> None:
                self.count += 1


        def attempt(counter: Counter, name: str, value: object) -> None:
            try:
                setattr(counter, name, value)
                print("set", name)
            except (TypeError, NotImplementedError) as error:
                print(type(error).__name__, error)


        counter = Counter()
        attempt(counter, "count", "text")
        attempt(counter, "count", None)
        attempt(counter, "count", True)
        attempt(counter, "add", 1)
        attempt(counter, "__class__", Counter)
        attempt(counter, "sizes", ["text"])
        print(counter.count)
        try:
            print(counter.sizes[0] + 1)
        except TypeError:
            print("TypeError")
    "#};
    let expected = indoc! {"
        TypeError expected int, got str
        TypeError expected int, got NoneType
        set count
        NotImplementedError the computed attribute name 'add' of a 'Counter' object is not supported
        NotImplementedError the computed attribute name '__class__' of a 'Counter' object is not supported
        set sizes
        True
        TypeError
    "};
    differential::native_prints(program, "3.14", expected);
}

// The annotations admit only generators, but nothing checks them.
#[test]
fn an_iterator_in_place_of_a_generator_lacks_its_methods() {
    differential::compare(indoc! {r#"
        from collections.abc import Callable, Generator
        from typing import Any


        def count() -> Generator[int, int, None]:
            print("sent", (yield 1))
            yield 2


        class Box:
            def __init__(self) -> None:
                self.items: Generator[int, int, None] = count()
                self.all: list[Generator[int, int, None]] = []

            @property
            def closing(self) -> int:
                return 1

            @closing.setter
            def closing(self, value: Generator[int, int, None]) -> None:
                value.close()
                print("closed")


        def argument() -> int:
            print("argument")
            return 5


        def use(items: Generator[int, int, None]) -> None:
            print(next(items))
            try:
                print(items.send(argument()))
            except AttributeError:
                print("no send")
            try:
                items.throw(ValueError(argument()))
            except AttributeError:
                print("no throw")
            except ValueError:
                print("thrown")
            try:
                items.close()
                print("closed")
            except AttributeError:
                print("no close")


        def bind(value: Any) -> None:
            held: list[Generator[int, int, None]] = value
            use(held[0])


        def values() -> list[object]:
            return [count(), iter([1]), filter(None, [1]), reversed([1])]


        call: Callable[..., None] = use
        calls: list[Callable[..., None]] = [call]
        for value in values():
            calls[0](value)
        for value in values():
            bind([value])
        for value in values():
            box = Box()
            for name in ["items", "all"]:
                setattr(box, name, [value] if name == "all" else value)
            use(box.items)
            try:
                box.all[0].close()
            except AttributeError:
                print("no close")
            for name in ["closing"]:
                try:
                    setattr(box, name, value)
                except AttributeError:
                    print("no close")
    "#});
}

#[test]
fn rejects_tests_and_receivers_that_ty_or_the_runtime_cannot_describe() {
    let program = indoc! {r#"
        class Node:
            def __init__(self) -> None:
                self.size = 1

            def lazy(self) -> int:
                if not hasattr(self, "cache"):
                    print("first")
                self.cache = 5
                return self.cache

            def grow(self) -> None:
                pass


        class Failure(Exception):
            pass


        def use(node: Node, maybe: Node | None, thing: object) -> None:
            setattr(maybe, "size", 1)
            setattr(thing, "size", 1)
            setattr(Node, "size", 1)
            setattr(Failure(), "size", 1)
            setattr(node, "grow", 1)
            setattr(node, "__class__", Node)
            print(hasattr("text", "upper"), hasattr(node, "__dict__"))
            found = hasattr(node, "cache")
            if found and bool(hasattr(node, "cache")):
                print("found")
            name = "size"
            if hasattr(node, name):
                print("named")


        def twice(node: Node) -> None:
            if hasattr(node, "extra"):
                delattr(node, "extra")
                if not hasattr(node, "extra"):
                    print("gone")
    "#};
    insta::assert_snapshot!(differential::rejected(program), @"
    input.py:6:16: error[unsupported-operation] test for the attribute `cache`, which the class declares but an object may lack, is not supported
    input.py:20:13: error[unsupported-operation] `setattr` of a value other than an object of the program's classes is not supported yet
    input.py:21:13: error[unsupported-operation] `setattr` of a value other than an object of the program's classes is not supported yet
    input.py:22:13: error[unsupported-operation] `setattr` of a value other than an object of the program's classes is not supported yet
    input.py:23:13: error[unsupported-operation] `setattr` of an exception is not supported yet
    input.py:24:5: error[unsupported-operation] replacing the method `grow` is not supported yet
    input.py:25:5: error[unsupported-operation] attribute `__class__` is not supported yet
    input.py:26:19: error[unsupported-operation] `hasattr` of a value other than an object of the program's classes is not supported yet
    input.py:26:37: error[unsupported-operation] attribute `__dict__` is not supported yet
    input.py:27:13: error[unsupported-operation] test for the attribute `cache`, which the class declares but an object may lack, is not supported
    input.py:28:23: error[unsupported-operation] test for the attribute `cache`, which the class declares but an object may lack, is not supported
    input.py:31:8: error[unsupported-operation] test for an attribute whose name a variable with one known value gives is not supported
    input.py:38:16: error[unsupported-operation] another test for the attribute `extra` of the same object is not supported
    ");
}

#[test]
fn getattr_with_a_computed_name() {
    differential::compare(include_str!("../fixtures/get_attributes.py"));
}

#[test]
fn values_of_type_any() {
    differential::compare(include_str!("../fixtures/any_values.py"));
}

// CPython binds, passes and returns a value of any type.
#[test]
fn a_value_of_type_any_converts_to_the_declared_type() {
    let program = indoc! {r#"
        class Sample:
            def __init__(self) -> None:
                self.ratio = 1.5
                self.names = ["a"]
                self.label = "text"


        def double(value: int) -> int:
            return value * 2


        def label(sample: Sample, name: str) -> str:
            return getattr(sample, name)


        def bind(sample: Sample, name: str) -> None:
            count: int = getattr(sample, name)
            print(count)


        def total(sample: Sample, name: str) -> None:
            values: list[int] = getattr(sample, name)
            print("bound", len(values))
            print(values[0] + 1)


        def attempt(step: int, sample: Sample) -> None:
            try:
                if step == 0:
                    bind(sample, "ratio")
                elif step == 1:
                    print(double(getattr(sample, "la" + "bel")))
                elif step == 2:
                    print(label(sample, "label"), label(sample, "names"))
                else:
                    total(sample, "names")
            except TypeError as error:
                print("TypeError", error)


        for step in range(4):
            attempt(step, Sample())
    "#};
    let expected = indoc! {"
        TypeError expected int, got float
        TypeError expected int, got str
        TypeError expected str, got list
        bound 1
        TypeError expected a number, got str
    "};
    differential::native_prints(program, "3.14", expected);
}

// A type checker could give `getattr` with a literal name the type of the
// attribute, but ty gives it `Any`.
#[test]
fn rejects_getattr_with_a_literal_name_or_an_unknown_receiver() {
    let program = indoc! {r#"
        from typing import Any


        class Node:
            def __init__(self) -> None:
                self.size = 1


        def use(node: Node, maybe: Node | None, thing: object, name: str) -> None:
            print(getattr(node, "size"))
            print(getattr(node, "size", None))
            print(getattr(maybe, name))
            print(getattr(thing, name))
            print(getattr(Node, name))
            print(getattr("text", name))


        def forward(node: Any, name: str) -> None:
            print(getattr(node, name))
    "#};
    insta::assert_snapshot!(differential::rejected(program), @"
    input.py:10:11: error[unsupported-operation] `getattr` with a literal name is not supported yet
    input.py:11:11: error[unsupported-operation] `getattr` with a literal name is not supported yet
    input.py:12:19: error[unsupported-operation] `getattr` of a value other than an object of the program's classes is not supported yet
    input.py:13:19: error[unsupported-operation] `getattr` of a value other than an object of the program's classes is not supported yet
    input.py:14:19: error[unsupported-operation] `getattr` of a value other than an object of the program's classes is not supported yet
    input.py:15:19: error[unsupported-operation] `getattr` of a value other than an object of the program's classes is not supported yet
    input.py:19:19: error[dynamic-type] `node` has type Any
    ");
}

#[test]
fn rejects_other_uses_of_a_value_of_type_any() {
    let program = include_str!("../fixtures/any_values_rejected.py");
    insta::assert_snapshot!(differential::rejected(program), @r#"
    input.py:8:13: error[dynamic-type] `Any` has type Any
    input.py:48:11: error[dynamic-type] `value` has type Any
    input.py:48:11: error[unsupported-syntax] attribute access is not supported yet
    input.py:49:11: error[dynamic-type] `value` has type Any
    input.py:50:11: error[dynamic-type] `value` has type Any
    input.py:51:11: error[dynamic-type] `value` has type Any
    input.py:52:12: error[dynamic-type] `value` has type Any
    input.py:53:11: error[dynamic-type] `value` has type Any
    input.py:54:11: error[dynamic-type] `value` has type Any
    input.py:54:11: error[unsupported-syntax] identity comparison where neither operand is known to be an object, a class or `None` is not supported yet
    input.py:55:16: error[dynamic-type] `value` has type Any
    input.py:56:15: error[dynamic-type] `value` has type Any
    input.py:57:11: error[dynamic-type] `value` has type Any
    input.py:58:11: error[dynamic-type] `value` has type Any
    input.py:59:14: error[dynamic-type] `value` has type Any
    input.py:60:12: error[dynamic-type] `value` has type Any
    input.py:61:12: error[dynamic-type] `value` has type Any
    input.py:62:17: error[dynamic-type] `value` has type Any
    input.py:63:15: error[dynamic-type] `value` has type Any
    input.py:63:27: error[dynamic-type] `value` has type Any
    input.py:67:8: error[dynamic-type] `value` has type Any
    input.py:69:11: error[dynamic-type] `value` has type Any
    input.py:71:17: error[dynamic-type] `value` has type Any
    input.py:73:12: error[dynamic-type] `value` has type Any
    input.py:74:11: error[dynamic-type] `value` has type Any
    input.py:77:10: error[unsupported-syntax] a `with` statement over a value that is not an object of the program's classes is not supported
    input.py:79:11: error[dynamic-type] `value` has type Any
    input.py:83:17: error[dynamic-type] `value` has type Any
    input.py:84:5: error[dynamic-type] `items["a"]` has type Any
    input.py:84:18: error[dynamic-type] `value` has type Any
    input.py:85:21: error[dynamic-type] `value` has type Any
    input.py:86:22: error[dynamic-type] `value` has type Any
    input.py:88:14: error[dynamic-type] `value` has type Any
    input.py:92:10: error[dynamic-type] `value` has type Any
    input.py:93:9: error[dynamic-type] `value` has type Any
    input.py:94:13: error[dynamic-type] `value` has type Any
    input.py:95:10: error[dynamic-type] `value` has type Any
    input.py:96:10: error[dynamic-type] `value` has type Any
    input.py:97:13: error[dynamic-type] `value` has type Any
    input.py:98:14: error[dynamic-type] `value` has type Any
    input.py:99:20: error[dynamic-type] `value` has type Any
    input.py:100:10: error[dynamic-type] `value` has type Any
    input.py:101:13: error[dynamic-type] `value` has type Any
    "#);
}

// The subclasses declare nothing, so that only their base stores `size`.
#[test]
fn setattr_reaches_an_attribute_that_only_a_base_declares() {
    differential::compare(indoc! {r#"
        class Base:
            size: int = 1


        class Leaf(Base):
            pass


        def change(leaf: Leaf, name: str, value: int) -> None:
            setattr(leaf, name, value)


        def show(base: Base) -> None:
            print(base.size)


        leaf = Leaf()
        change(leaf, "size", 5)
        show(leaf)
        show(Leaf())
        setattr(leaf, "size", 6)
        print(leaf.size, Base.size)
    "#});
}

#[test]
fn rejects_what_a_change_through_a_subclass_makes_wrong() {
    let program = indoc! {r#"
        class Base:
            size: int
            limit: int | None

            def __init__(self) -> None:
                self.size = 1
                self.limit = 2


        class Leaf(Base):
            pass


        def drop(leaf: Leaf, name: str) -> None:
            delattr(leaf, name)


        def clear(leaf: Leaf) -> None:
            setattr(leaf, "limit", None)


        def matched(base: Base) -> str:
            match base:
                case Base(size=_):
                    return "there"
            return "missing"


        def tested(base: Base) -> str:
            if not hasattr(base, "size"):
                return "missing"
            return "there"


        def limited(base: Base, leaf: Leaf) -> int:
            if base.limit is not None:
                clear(leaf)
                return base.limit
            return 0
    "#};
    insta::assert_snapshot!(differential::rejected(program), @"
    input.py:24:24: error[unsupported-syntax] class pattern without a guard that reads `size`, which an object may lack, is not supported
    input.py:30:12: error[unsupported-operation] test for the attribute `size`, which the class declares but an object may lack, is not supported
    input.py:38:16: error[unsupported-operation] narrowing the attribute `limit`, which other code can change, without first storing it in a local variable is not supported
    ");
}

#[test]
fn rejects_setattr_and_delattr_as_values() {
    let program = indoc! {r#"
        class Point:
            def __init__(self) -> None:
                self.x = 1


        point = Point()
        print(list(map(delattr, [point], ["x"])))
        print(list(map(setattr, [point], ["x"], [2])))
        remove = delattr
        changes = [setattr]
        print(list(map(hasattr, [point], ["x"])))
        print(list(map(getattr, [point], ["x"])))
    "#};
    insta::assert_snapshot!(differential::rejected(program), @"
    input.py:7:16: error[unsupported-syntax] `delattr` as a value is not supported
    input.py:8:16: error[unsupported-syntax] `setattr` as a value is not supported
    input.py:9:10: error[unsupported-syntax] `delattr` as a value is not supported
    input.py:10:12: error[unsupported-syntax] `setattr` as a value is not supported
    ");
}

#[test]
fn a_value_of_type_any_as_an_argument_of_an_object_with_call() {
    differential::compare(indoc! {r#"
        from typing import Any


        class Scale:
            def __call__(self, value: int, *, factor: int = 2) -> int:
                return value * factor


        class Double(Scale):
            pass


        class Holder:
            def __init__(self) -> None:
                self.scale = Double()

            def run(self, value: Any) -> int:
                return self.scale(value, factor=value)


        def run(scale: Scale, value: Any) -> None:
            try:
                print(scale(value))
            except TypeError:
                print("TypeError")


        run(Scale(), 3)
        run(Double(), None)
        print(Holder().run(4))
    "#});
}

// Nothing else here reads a function from a value, which would also make the
// classes give their `__call__`.
#[test]
fn callable_alone_finds_the_call_method_of_an_object() {
    differential::compare(indoc! {"
        class Caller:
            def __call__(self) -> int:
                return 1


        class Leaf(Caller):
            pass


        class Plain:
            pass


        print(callable(Caller()), callable(Leaf()), callable(Plain()))
    "});
}

#[test]
fn callable_as_a_function_value_finds_the_call_method_of_an_object() {
    differential::compare(indoc! {"
        class Caller:
            def __call__(self) -> int:
                return 1


        print(list(map(callable, [Caller(), 1])))
    "});
}

#[test]
fn classes_in_code_that_never_runs() {
    differential::compare(indoc! {"
        if False:

            class Hidden:
                pass


        def early() -> int:
            return 1

            class Late:
                size: int = 1


        print(early())
    "});
}

// The report holds only the base class that the gate rejects.
#[test]
fn reads_attributes_of_rejected_bases_in_try() {
    insta::assert_snapshot!(differential::rejected(indoc! {"
        import threading


        class Worker(threading.Thread):
            def stop(self) -> None:
                try:
                    self.join()
                except RuntimeError:
                    print('not started')


        Worker().stop()
    "}), @"
    input.py:1:8: error[unsupported-syntax] importing `threading` from outside the source root is not supported yet
    input.py:4:14: error[unsupported-syntax] base class from outside the program is not supported yet
    ");
}
