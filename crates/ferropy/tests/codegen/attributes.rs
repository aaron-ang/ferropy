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
