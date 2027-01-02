use indoc::indoc;

use crate::report;

#[test]
fn classes_defined_in_functions() {
    let errors = report(indoc! {"
        from dataclasses import dataclass


        class Base:
            def value(self) -> int:
                return 0


        def make(n: int) -> Base:
            class Derived(Base):
                size = n

                def value(self, extra: int = n) -> int:
                    return self.size + extra

            return Derived()


        def run(n: int) -> int:
            class Stop(Exception):
                pass

            if n == 0:
                raise Stop
            try:
                return run(n - 1)
            except Stop:
                return n


        def pair() -> object:
            @dataclass
            class Pair:
                a: int = 1

            return Pair()


        def in_block(flag: bool) -> None:
            if flag:
                class Hidden:
                    pass


        def outer() -> None:
            def inner() -> None:
                class Nested:
                    pass


        class Outer:
            def method(self) -> None:
                class InMethod:
                    pass
    "});
    insta::assert_snapshot!(errors, @"
    input.py:10:11: error[unsupported-syntax] class defined in a function is not supported yet
    input.py:20:11: error[unsupported-syntax] class defined in a function is not supported yet
    input.py:33:11: error[unsupported-syntax] class defined in a function is not supported yet
    input.py:41:15: error[unsupported-syntax] class defined in a block is not supported yet
    input.py:47:15: error[unsupported-syntax] class defined in a function is not supported yet
    input.py:53:15: error[unsupported-syntax] class defined in a function is not supported yet
    ");
}

#[test]
fn class_statements() {
    let errors = report(indoc! {"
        class Base:
            x = 1


        class Derived(Base):
            pass


        class MyInt(int):
            pass


        class Meta(type):
            pass


        class WithMeta(metaclass=Meta):
            pass


        class Generic1[*Ts]:
            pass


        def deco(c: type) -> type:
            return c


        @deco
        class Decorated:
            pass


        if Base.x:

            class InBlock:
                pass


        class Outer:
            class Inner:
                pass


        class Base:
            pass
    "});
    insta::assert_snapshot!(errors, @"
    input.py:9:13: error[unsupported-syntax] base class from outside the program is not supported yet
    input.py:21:7: error[unsupported-syntax] `TypeVarTuple` type parameter is not supported
    input.py:29:1: error[unsupported-syntax] class decorator is not supported yet
    input.py:36:11: error[unsupported-syntax] class defined in a block is not supported yet
    input.py:41:11: error[unsupported-syntax] class defined in a class is not supported yet
    input.py:45:7: error[unsupported-syntax] redefinition of `Base` is not supported
    ");
}

#[test]
fn class_bodies() {
    let errors = report(indoc! {r#"
        class Dunder:
            def __lt__(self, other: int) -> bool:
                return True

            def __call__(self, key: int) -> int:
                return 1

            __hash__ = None


        class Twice:
            a = 1
            a = 2

            def g(self) -> None:
                pass

            def g(self) -> None:
                pass


        class Body:
            for i in range(3):
                pass
            x, y = 1, 2
            if True:
                z = 1
            print("hi")


        class NoSelf:
            def h() -> None:
                pass

            def __del__(self, x: int) -> None:
                pass

            @property
            def v(self) -> int:
                return 1

            @v.setter
            def v(self, *x: int) -> None:
                pass


        # The rejected members leave their uses without a report of their own.
        def use(value: NoSelf) -> int:
            value.v = 3
            return value.v
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:8:5: error[unsupported-syntax] binding `__hash__` in a class body is not supported yet
    input.py:13:5: error[unsupported-syntax] binding `a` twice in a class body is not supported
    input.py:18:9: error[unsupported-syntax] binding `g` twice in a class body is not supported
    input.py:23:5: error[unsupported-syntax] class body statement other than an assignment to a name is not supported
    input.py:25:5: error[unsupported-syntax] class body statement other than an assignment to a name is not supported
    input.py:26:5: error[unsupported-syntax] class body statement other than an assignment to a name is not supported
    input.py:28:5: error[unsupported-syntax] class body statement other than an assignment to a name is not supported
    input.py:32:9: error[unsupported-syntax] method without a positional parameter for its instance or class is not supported
    input.py:35:9: error[unsupported-syntax] `__del__` with parameters other than the 1 that Python passes by position is not supported
    input.py:43:9: error[unsupported-syntax] `v` with parameters other than the 2 that Python passes by position is not supported
    ");
}

#[test]
fn slots() {
    let errors = report(indoc! {r#"
        class Slots:
            __slots__ = ("a",)

            def __init__(self) -> None:
                self.a = 1
                self.b = 2


        names = ("q",)


        class Slots2:
            __slots__ = names


        class Slots3:
            __slots__ = ("a",)
            a = 1
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:6:9: error[missing-attribute] Unresolved attribute `b` on type `Self@__init__`
    input.py:6:9: error[unsupported-syntax] assigning attribute `b`, which `__slots__` leaves out is not supported
    input.py:13:5: error[unsupported-syntax] `__slots__` other than literal names is not supported
    input.py:17:5: error[unsupported-syntax] `__slots__` with `a`, which the class body binds is not supported
    input.py:18:5: error[invalid-assignment] Class variable `a` conflicts with an instance slot
    ");
}

#[test]
fn attributes() {
    let errors = report(indoc! {"
        class Base:
            x = 1

            def m(self) -> int:
                return 1

            @property
            def p(self) -> int:
                return 1


        b = Base()
        m = b.m
        p = Base.p
        print(b.__dict__, b.__class__, Base.__name__)
        c = Base
        del Base.x
        b.m = 3
        Base.y = 3
        fn = Base.m
        b.p = 3


        class Two:
            def __init__(self) -> None:
                self.cb = len

            def m(self) -> int:
                return 2


        def u(v: Base | Two) -> int:
            return v.m()


        def o(v: Base | None) -> int:
            return v.m()


        print(type(b) is Base)
        print(b is 5, [1] is [1])
    "});
    insta::assert_snapshot!(errors, @"
    input.py:14:5: error[unsupported-syntax] property `p` as a value is not supported yet
    input.py:15:7: error[unsupported-syntax] attribute `__dict__` is not supported yet
    input.py:15:19: error[unsupported-syntax] attribute `__class__` is not supported yet
    input.py:17:5: error[unsupported-syntax] deleting the class attribute `x` is not supported
    input.py:18:1: error[invalid-assignment] Object of type `Literal[3]` is not assignable to attribute `m` of type `() -> int`
    input.py:18:1: error[unsupported-syntax] replacing the method `m` is not supported yet
    input.py:19:1: error[missing-attribute] Unresolved attribute `y` on type `<class 'Base'>`.
    input.py:19:1: error[unsupported-syntax] attribute `y` of a class whose body does not assign it is not supported yet
    input.py:21:1: error[invalid-assignment] Cannot assign to read-only property `p` on object of type `Base`: Attempted assignment to `Base.p` here
    input.py:37:12: error[unsupported-union] `v` has union type Base | None where it needs one type
    input.py:37:12: error[missing-union-attribute] Attribute `m` is not defined on `None` in union `Base | None`
    input.py:41:15: error[unsupported-syntax] identity comparison where neither operand is known to be an object, a class or `None` is not supported yet
    ");
}

#[test]
fn literal_values_that_a_call_replaces() {
    let errors = report(indoc! {r#"
        def change(xs: list[int]) -> None:
            xs[0] = 1


        def follows(xs: list[int]) -> int:
            xs[0] = 0
            change(xs)
            if xs[0] == 0:
                return 1
            return 2


        def has_else(xs: list[int]) -> int:
            xs[0] = 0
            change(xs)
            if xs[0] == 0:
                return 1
            else:
                return 2


        def has_cases(xs: list[int]) -> int:
            xs[0] = 0
            change(xs)
            match xs[0]:
                case 0:
                    return 1
                case _:
                    return 2


        def change_entry(entries: dict[str, int]) -> None:
            entries["a"] = 1


        def entry(entries: dict[str, int]) -> int:
            entries["a"] = 0
            change_entry(entries)
            if entries["a"] == 0:
                return 1
            return 2


        class Counter:
            def __init__(self) -> None:
                self.count = 0

            def change(self) -> None:
                self.count = 1

            def own(self) -> int:
                self.count = 0
                self.change()
                if self.count == 0:
                    return 1
                return 2


        def attribute(counter: Counter) -> int:
            counter.count = 0
            counter.change()
            match counter.count:
                case 0:
                    return 1
            return 2


        def captured(counter: Counter) -> int:
            counter.count = 0
            counter.change()
            match counter.count:
                case count if count == 0:
                    return 1
            return 2
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:8:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:16:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:25:11: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:39:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:54:12: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:62:11: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:71:11: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:72:23: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    ");
}

#[test]
fn stale_tests_that_guard_an_assignment() {
    let errors = report(indoc! {r#"
        class Flag:
            def __init__(self) -> None:
                self.done = False
                self.count = 0

            def run(self) -> None:
                self.done = True
                self.count = 7

            def assigns(self) -> str | None:
                self.done = False
                self.run()
                name: str | None = "a"
                if not self.done:
                    name = None
                return name

            def matches(self) -> str | None:
                self.count = 0
                self.run()
                name: str | None = "a"
                match self.count:
                    case 0 | 1:
                        name = None
                return name

            def binds(self) -> str | None:
                self.done = False
                self.run()
                name: str | None = "a"
                if not self.done and (name := None) is None:
                    print("done")
                return name

            def returns(self) -> int:
                self.done = False
                self.run()
                if not self.done:
                    return 1

            def only_prints(self) -> None:
                self.done = False
                self.run()
                if not self.done:
                    print("not done")
                print("ran")

            def ends(self) -> None:
                self.count = 0
                self.run()
                if self.count == 0:
                    self.done = False

            def undecided(self, count: int) -> str:
                self.count = count
                name = "a"
                match self.count:
                    case 0:
                        name = "b"
                return name
                print("never")

            def narrows(self, name: str | None) -> str | None:
                self.done = False
                self.run()
                if not self.done and name is None:
                    print("not done")
                else:
                    return name
                return None

            def narrows_before(self, name: str | None) -> str | None:
                self.done = False
                self.run()
                if name is None or self.done:
                    return name
                return None

            def tick(self) -> None:
                self.count += 1

            def elements(self, name: str) -> str:
                match (self.count, name):
                    case (0, found):
                        return found
                    case (4 as count, _):
                        return str(count)
                return "none"


        def item(counts: list[int], flag: Flag) -> str | None:
            counts[0] = 0
            flag.run()
            name: str | None = "a"
            if counts[0] == 0:
                name = None
            return name
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:14:12: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:22:15: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:31:12: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:38:12: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:66:12: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:75:28: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:95:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    ");
}

#[test]
fn stale_values_that_narrow_a_variable() {
    let errors = report(indoc! {r#"
        class Flag:
            def __init__(self) -> None:
                self.done = False
                self.best: int | None = None
                self.count = 0

            def run(self) -> None:
                self.done = True
                self.best = 3
                self.count = 3


        def equal_flag(flag: Flag, wanted: bool) -> str:
            flag.done = False
            flag.run()
            if wanted == flag.done:
                if wanted:
                    return "done"
                return "not done"
            return "other"


        def equal_number(flag: Flag, number: int | None) -> None:
            flag.best = None
            flag.run()
            if number == flag.best:
                print(number)


        def equal_item(items: list[bool], flag: Flag, wanted: bool) -> None:
            items[0] = False
            flag.run()
            if wanted != items[0]:
                print("other")
            elif wanted:
                print("set")


        def equal_case(flag: Flag, wanted: bool) -> None:
            flag.done = False
            flag.run()
            match wanted:
                case flag.done:
                    print("done" if wanted else "not done")


        def guarded_case(flag: Flag, name: str | None) -> None:
            flag.done = False
            flag.run()
            match name:
                case None if not flag.done:
                    print("not done")
                case _:
                    print(name)


        # Comparing a variable of one class other than `bool` leaves its type.
        def plain(flag: Flag, number: int) -> None:
            flag.count = 1
            flag.run()
            if number == flag.count:
                print(number)
            flag.done = False
            flag.run()
            match number:
                case 1:
                    print("one")
                case _ if not flag.done:
                    print("not done")
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:16:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:26:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:33:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:43:14: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:51:22: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    ");
}

#[test]
fn tests_decided_by_an_earlier_assignment() {
    let errors = report(indoc! {r#"
        class Flag:
            def __init__(self) -> None:
                self.done = False
                self.next: Flag | None = None

            def run(self) -> None:
                self.done = True
                self.next = self

            def direct(self) -> None:
                self.done = False
                self.run()
                if self.done:
                    print("done")

            def through_a_name(self) -> str:
                self.done = False
                self.run()
                done = self.done
                return "yes" if done else "no"

            def guard(self) -> None:
                if self.next is None:
                    self.run()
                    if self.next is None:
                        return
                    print("filled")

            # Nothing follows the loop, so its type does not matter.
            def loop(self) -> None:
                self.done = False
                while not self.done:
                    self.run()


        class Fixed:
            debug = False


        if Fixed.debug:
            print("never")


        def fill(state: dict[str, bool]) -> None:
            state["done"] = True


        def item(state: dict[str, bool]) -> None:
            state["done"] = False
            fill(state)
            done = state["done"]
            if done:
                print("done")


        def other() -> None:
            done = False
            if done:
                print("done")
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:13:12: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:20:25: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:25:16: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:52:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    ");
}

#[test]
fn accessors_and_private_names() {
    let errors = report(indoc! {r#"
        def __helper() -> int:
            return 1


        class Pair:
            @property
            def twice(self) -> int:
                return 1

            @property
            def twice(self) -> int:
                return 2

            @property
            def first(self) -> int:
                return __helper()

            @first.setter
            def second(self, value: int) -> None:
                pass

            def third(self=print("default")) -> None:
                pass
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:11:9: error[unsupported-syntax] binding `twice` twice in a class body is not supported
    input.py:16:16: error[unsupported-syntax] private name `__helper` of the module in a class is not supported
    input.py:18:5: error[unsupported-syntax] `staticmethod`, `classmethod` or a property with another decorator is not supported
    input.py:22:20: error[unsupported-syntax] default value of an instance or class parameter is not supported
    ");
}

#[test]
fn class_bodies_that_read_what_they_bind() {
    let errors = report(indoc! {r"
        limit = 1


        class Limits:
            limit = limit


        class Declared:
            limit: int
            copy = limit


        class Node:
            order = sorted([2, 1], key=lambda n: Node.scale(n))

            @staticmethod
            def scale(n: int) -> int:
                return n
    "});
    insta::assert_snapshot!(errors, @"
    input.py:5:13: error[unsupported-operation] reading `limit` where the class body that also binds it cannot give its value is not supported
    input.py:10:12: error[unsupported-operation] reading `limit` where the class body that also binds it cannot give its value is not supported
    input.py:14:42: error[possibly-unbound] reading `Node` where its definition may not have run is not supported
    ");
}

#[test]
fn attributes_that_an_early_exit_leaves_with_another_type() {
    let errors = report(indoc! {r#"
        class Slot:
            def __init__(self) -> None:
                self.value: int | str = 0
                self.next: Slot | None = None
                self.count = 0

            def fail(self) -> None:
                raise ValueError("fail")

            def read(self) -> None:
                try:
                    self.value = 1
                    self.fail()
                    self.value = "b"
                finally:
                    print(self.value * 2)

            def update(self) -> None:
                try:
                    self.value = 1
                    self.fail()
                    self.value = "b"
                finally:
                    self.value *= 2

            def test(self) -> None:
                try:
                    if self.next is not None:
                        return
                finally:
                    print(self.next is None)

            def branches(self, other: bool) -> None:
                try:
                    self.value = 1
                    self.fail()
                    self.value = "b"
                finally:
                    if other:
                        self.value = 2
                        print(self.value + 1)
                    else:
                        print(self.value * 2)

            # The reads of `next` and `count` cover every value. An assignment in
            # the clause does not make the read of `value` after it accepted.
            def close(self, other: "Slot | None") -> None:
                try:
                    self.next = other
                    self.count = 1
                    self.fail()
                    self.count += 1
                finally:
                    if self.next is not None:
                        print(self.count)
                    self.value = 2
                    print(self.value + 1)
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:16:19: error[unsupported-syntax] reading `self.value` where a `try` statement that ends early can leave another type is not supported yet
    input.py:24:13: error[unsupported-syntax] reading `self.value` where a `try` statement that ends early can leave another type is not supported yet
    input.py:31:19: error[unsupported-syntax] reading `self.next` where a `try` statement that ends early can leave another type is not supported yet
    input.py:41:23: error[unsupported-syntax] reading `self.value` where a `try` statement that ends early can leave another type is not supported yet
    input.py:43:23: error[unsupported-syntax] reading `self.value` where a `try` statement that ends early can leave another type is not supported yet
    input.py:57:19: error[unsupported-syntax] reading `self.value` where a `try` statement that ends early can leave another type is not supported yet
    ");
}

#[test]
fn a_global_that_a_method_binds_to_self() {
    let errors = report(indoc! {"
        class A:
            def install(self) -> None:
                global current
                current = self


        class B:
            def shows(self) -> bool:
                return current is None


        current = None
    "});
    insta::assert_snapshot!(errors, @"input.py:9:16: error[unsupported-syntax] reading `current` as the `Self` of the method that assigns it is not supported");
}

#[test]
fn base_classes() {
    let errors = report(indoc! {"
        import collections


        class A:
            pass


        class B:
            pass


        class Object(A, object):
            pass


        class Several(A, B):
            pass


        class External(collections.UserDict[str, int]):
            pass


        def pick() -> type[A]:
            return A


        class Computed(pick()):
            pass


        def common(value: Object | B) -> None:
            print(value.missing)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:1:8: error[unsupported-syntax] importing `collections` from outside the source root is not supported yet
    input.py:20:16: error[unsupported-syntax] base class from outside the program is not supported yet
    input.py:28:16: warning[unsupported-base] Unsupported class base with type `type[A]`
    input.py:28:16: error[unsupported-syntax] base class other than the name of a class is not supported yet
    input.py:33:11: error[missing-attribute] Object of type `Object | B` has no attribute `missing`
    ");
}

#[test]
fn overrides_of_another_kind() {
    let errors = report(indoc! {"
        class Base:
            limit = 1

            def __init__(self) -> None:
                self.size = 1

            def go(self) -> int:
                return 1

            @staticmethod
            def helper() -> int:
                return 1

            @property
            def level(self) -> int:
                return 1

            @level.setter
            def level(self, value: int) -> None:
                pass


        class Derived(Base):
            go = 1

            def limit(self) -> int:
                return 1

            @property
            def size(self) -> int:
                return 1

            def helper(self) -> int:
                return 1

            @property
            def level(self) -> int:
                return 2


        class Slots:
            __slots__ = ('a',)
            b = 1


        class MoreSlots(Slots):
            __slots__ = ('b',)
            a = 1
    "});
    insta::assert_snapshot!(errors, @"
    input.py:24:5: error[unsupported-syntax] overriding `go` of `Base` with another kind of attribute is not supported
    input.py:26:9: error[unsupported-syntax] overriding `limit` of `Base` with another kind of attribute is not supported
    input.py:30:9: error[unsupported-syntax] overriding `size` of `Base` with another kind of attribute is not supported
    input.py:33:9: error[unsupported-syntax] overriding `helper` of `Base` with another kind of attribute is not supported
    input.py:37:9: error[incompatible-property-override] Invalid override of attribute `level`: Read-only attribute overrides a writable attribute
    input.py:37:9: error[unsupported-syntax] overriding property `level` of `Base` without its setter is not supported
    input.py:47:5: error[unsupported-syntax] `__slots__` with `b`, which the body of `Slots` binds, is not supported
    input.py:48:5: error[unsupported-syntax] binding `a`, which `__slots__` of `Slots` lists, is not supported
    ");
}

#[test]
fn a_rejected_override_that_a_call_through_the_base_class_reaches() {
    let errors = report(indoc! {"
        class Base:
            @property
            def level(self) -> int:
                return 1

            @level.setter
            def level(self, value: int, /) -> None:
                pass


        class Derived(Base):
            @property
            def level(self) -> int:
                return 2

            @level.setter
            def level(self, *values: int) -> None:
                pass


        def use(value: Base) -> int:
            value.level = 3
            value.level += 1
            return value.level
    "});
    insta::assert_snapshot!(errors, @"input.py:17:9: error[unsupported-syntax] `level` with parameters other than the 2 that Python passes by position is not supported");
}

#[test]
fn values_of_another_type_than_in_a_base_class() {
    let errors = report(indoc! {"
        class Base:
            limit = 1

            def __init__(self) -> None:
                self.size = 1
                self.name = 'a'

            def label(self) -> str:
                return self.name


        class Derived(Base):
            limit = 'b'
            size: str

            def __init__(self) -> None:
                super().__init__()
                self.name = 2


        class Slots:
            __slots__ = ('size',)

            def __init__(self) -> None:
                self.size = 1


        class Text(Slots):
            def __init__(self) -> None:
                super().__init__()
                self.size = 'a'


        # Values that the types in `Base` cover.
        class Same(Base):
            limit = 2

            def __init__(self) -> None:
                super().__init__()
                self.name = 'b'
    "});
    insta::assert_snapshot!(errors, @"
    input.py:13:5: error[unsupported-syntax] overriding `limit` of `Base` with a value of another type is not supported
    input.py:14:5: error[unsupported-syntax] overriding `size` of `Base` with a value of another type is not supported
    input.py:18:9: error[unsupported-syntax] overriding `name` of `Base` with a value of another type is not supported
    input.py:31:9: error[unsupported-syntax] overriding `size` of `Slots` with a value of another type is not supported
    ");
}

#[test]
fn base_classes_that_conflict() {
    let errors = report(indoc! {"
        class Left:
            limit = 1
            same = 1

            def __init__(self) -> None:
                self.size = 1
                self.plain = 1

            def go(self) -> int:
                return 1


        class Right:
            limit = 'one'
            same = 2

            def __init__(self) -> None:
                self.size = 'one'
                self.plain = 2

            def go(self) -> str:
                return 'one'


        class Methods:
            def size(self) -> int:
                return 1


        class Both(Left, Right):
            pass


        class Below(Both):
            pass


        class Hidden(Methods, Left):
            pass


        class Declares:
            limit: str


        class Declared(Declares, Left):
            pass


        class Agrees(Declares, Right):
            pass


        class Slots:
            __slots__ = ('a',)


        class OtherSlots:
            __slots__ = ('b',)


        class Layout(Slots, OtherSlots):
            pass


        class Order(Left, Both):
            pass


        def pick(value: Left) -> None:
            if isinstance(value, Slots):
                print(value.a)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:30:7: error[unsupported-syntax] inheriting `limit` from `Left` and `Right`, which define it differently, is not supported
    input.py:30:7: error[unsupported-syntax] inheriting `size` from `Left` and `Right`, which define it differently, is not supported
    input.py:30:7: error[incompatible-method-override] Base classes for class `Both` define method `go` incompatibly: `Left.go` is incompatible with `Right.go`
    input.py:38:7: error[unsupported-syntax] inheriting `size` from `Methods` and `Left`, which define it differently, is not supported
    input.py:46:7: error[unsupported-syntax] inheriting `limit` from `Declares` and `Left`, which define it differently, is not supported
    input.py:62:7: error[instance-layout-conflict] Class will raise `TypeError` at runtime due to incompatible bases: Bases `Slots` and `OtherSlots` cannot be combined in multiple inheritance
    input.py:66:7: error[inconsistent-mro] Cannot create a consistent method resolution order (MRO) for class `Order` with bases list `[<class 'Left'>, <class 'Both'>]`
    input.py:72:15: error[unsupported-type] `value` has type Left & Slots
    ");
}

#[test]
fn super_call_that_reaches_another_base_class() {
    let errors = report(indoc! {"
        class Named:
            def __init__(self, name: str) -> None:
                self.name = name


        class Counted:
            def __init__(self) -> None:
                super().__init__()
                self.count = 0


        class Item(Counted, Named):
            pass


        Item()
    "});
    insta::assert_snapshot!(errors, @"input.py:7:9: error[unsupported-operation] inheriting `__init__` in class `Item`, which overrides what the method uses with other types, is not supported");
}

#[test]
fn super_calls() {
    let errors = report(indoc! {"
        class Base:
            limit = 1

            def __init__(self) -> None:
                self.size = 1

            def go(self) -> int:
                return 1

            @property
            def level(self) -> int:
                return 1


        class Derived(Base):
            def go(self) -> int:
                super().limit = 2
                print(super().size, super().go, super())
                print([super().go() for _ in range(2)])
                return super(Derived, self).go()

            @classmethod
            def make(cls) -> None:
                print(super().level)
                cls.limit = 3

            @staticmethod
            def plain() -> int:
                return super().go()


        Derived.limit = 2


        class Last(Derived):
            pass


        def outside() -> None:
            super().go()
    "});
    insta::assert_snapshot!(errors, @"
    input.py:17:9: error[invalid-assignment] Cannot assign to attribute `limit` on type `<super: <class 'Derived'>, Self@go>`
    input.py:18:15: error[missing-attribute] Object of type `<super: <class 'Derived'>, Self@go>` has no attribute `size`
    input.py:18:29: error[unsupported-syntax] method `go` as a value is not supported yet
    input.py:18:41: error[unsupported-type] `super()` has type <super: <class 'Derived'>, Self@go>
    input.py:19:16: error[unavailable-implicit-super-arguments] Cannot determine implicit arguments for 'super()' in this context
    input.py:20:16: error[unsupported-syntax] `super` with arguments is not supported
    input.py:24:15: error[unsupported-syntax] property `level` as a value is not supported yet
    input.py:25:9: error[unsupported-syntax] assigning attribute `limit` of a class that can inherit it is not supported yet
    input.py:29:16: error[unavailable-implicit-super-arguments] Cannot determine implicit arguments for 'super()' in this context
    input.py:32:1: error[unsupported-syntax] assigning attribute `limit` of a class that can inherit it is not supported yet
    input.py:40:5: error[unavailable-implicit-super-arguments] Cannot determine implicit arguments for 'super()' in this context
    ");
}

#[test]
fn inherited_method_with_other_types() {
    let errors = report(indoc! {"
        class Base:
            def __init__(self, size: int) -> None:
                self.size = size

            @classmethod
            def make(cls) -> 'Base':
                return cls(1)


        class Pair(Base):
            def __init__(self, size: int, other: int) -> None:
                super().__init__(size)
                self.other = other


        Base.make()
        Pair.make()
    "});
    insta::assert_snapshot!(errors, @"input.py:6:9: error[unsupported-operation] inheriting `make` in class `Pair`, which overrides what the method uses with other types, is not supported");

    let errors = report(indoc! {"
        from collections.abc import Callable


        def double(value: int) -> int:
            return value * 2


        class Base:
            def __init__(self, change: Callable[[int], int]) -> None:
                self.size = change(1)

            @classmethod
            def make(cls) -> 'Base':
                return cls(double)


        class Fixed(Base):
            def __init__(self, size: int) -> None:
                super().__init__(double)


        Base.make()
        Fixed.make()
    "});
    insta::assert_snapshot!(errors, @"input.py:13:9: error[unsupported-operation] inheriting `make` in class `Fixed`, which overrides what the method uses with other types, is not supported");
}

#[test]
fn unpacking_in_a_call_of_several_methods() {
    let errors = report(indoc! {"
        class Base:
            def go(self, size: int) -> int:
                return size


        class Derived(Base):
            def go(self, size: int) -> int:
                return size + 1


        def run(base: Base, options: dict[str, int]) -> int:
            return Base.go(base, **options)
    "});
    insta::assert_snapshot!(errors, @"input.py:12:12: error[unsupported-operation] argument unpacking after an explicit object in a call that can run several methods is not supported");
}

#[test]
fn method_call_with_the_object_by_keyword() {
    let errors = report(indoc! {"
        class Base:
            def go(self) -> int:
                return 1


        Base.go(self=Base())
    "});
    insta::assert_snapshot!(errors, @"input.py:6:1: error[unsupported-operation] calling a method of a class without the object as the first positional argument is not supported");
}

#[test]
fn text_methods() {
    let errors = report(indoc! {r#"
        from collections.abc import Iterator


        class Alias:
            def __str__(self) -> str:
                return "s"

            __repr__ = __str__


        class Items:
            def __str__(self):
                yield "a"


        class Untyped:
            def __repr__(self):
                return "u"


        class Later:
            async def __str__(self) -> str:
                return ""


        class Attribute:
            @property
            def __str__(self) -> str:
                return ""


        class Static:
            @staticmethod
            def __str__() -> str:
                return ""

            @classmethod
            def __repr__(cls) -> str:
                return ""

            @classmethod
            def __del__(cls) -> None:
                pass


        class Lines:
            def __str__(self) -> Iterator[str]:
                yield "a"


        class Extra:
            def __str__(self, x: int = 1) -> str:
                return object.__repr__(self)


        method = Extra().__str__
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:8:5: error[unsupported-syntax] binding `__repr__` in a class body is not supported yet
    input.py:12:9: error[missing-annotation] unannotated return for `__str__`
    input.py:17:9: error[missing-annotation] unannotated return for `__repr__`
    input.py:22:15: error[unsupported-syntax] `async` method `__str__` is not supported yet
    input.py:22:15: error[incompatible-method-override] Invalid override of method `__str__`: Definition is incompatible with `object.__str__`
    input.py:28:9: error[incompatible-property-override] Invalid override of attribute `__str__`: Read type `str` is not assignable to inherited read type `() -> str`
    input.py:28:9: error[unsupported-syntax] decorator on `__str__` is not supported
    input.py:34:9: error[unsupported-syntax] `__str__` with parameters other than the 1 that Python passes by position is not supported
    input.py:34:9: error[unsupported-syntax] decorator on `__str__` is not supported
    input.py:38:9: error[unsupported-syntax] decorator on `__repr__` is not supported
    input.py:42:9: error[unsupported-syntax] decorator on `__del__` is not supported
    input.py:47:9: error[incompatible-method-override] Invalid override of method `__str__`: Definition is incompatible with `object.__str__`
    input.py:52:9: error[unsupported-syntax] `__str__` with parameters other than the 1 that Python passes by position is not supported
    input.py:53:16: error[unsupported-operation] method `__repr__` of `<class 'object'>` is not supported
    input.py:56:10: error[unsupported-syntax] attribute `__str__` is not supported yet
    ");
}

#[test]
fn equality_methods() {
    let errors = report(indoc! {r#"
        class A:
            def __eq__(self, other: "A") -> bool:
                return True


        class B:
            def __eq__(self, other: object) -> int:
                return 1


        class C:
            def __eq__(self, other: object, more: int = 1) -> bool:
                return NotImplemented


        class D:
            @staticmethod
            def __eq__(a: object, b: object) -> bool:
                return True


        class E(C):
            def __eq__(self, other: object) -> bool:
                if super().__eq__(other):
                    return True
                x = NotImplemented
                return super().__eq__(other)

            def same(self, other: object) -> bool:
                return super().__eq__(other)

            def tell(self) -> bool:
                return NotImplemented


        class F(A):
            def __eq__(self, other: object) -> bool:
                return True if other == 1 else NotImplemented

            def __hash__(self, x: int) -> int:
                return super().__hash__()

            def __ne__(self, other: object) -> bool:
                return True


        print(C().__eq__(1), C.__eq__(C(), 1), hash(C().__hash__()))
        f = C().__eq__


        class Loose:
            def __eq__(self, other: "Loose") -> bool:  # type: ignore
                return True


        class Union:
            def __eq__(self, other: int | str) -> bool:  # type: ignore
                return True
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:2:9: error[incompatible-method-override] Invalid override of method `__eq__`: Definition is incompatible with `object.__eq__`
    input.py:2:29: error[unsupported-syntax] `__eq__` with a parameter of a type other than `object` is not supported
    input.py:7:9: error[incompatible-method-override] Invalid override of method `__eq__`: Definition is incompatible with `object.__eq__`
    input.py:7:40: error[unsupported-syntax] `__eq__` that returns a type other than `bool` is not supported
    input.py:12:9: error[unsupported-syntax] `__eq__` with parameters other than the 2 that Python passes by position is not supported
    input.py:18:9: error[unsupported-syntax] decorator on `__eq__` is not supported
    input.py:18:9: error[incompatible-method-override] Invalid override of method `__eq__`: Definition is incompatible with `object.__eq__`
    input.py:23:9: error[incompatible-method-override] Invalid override of method `__eq__`: Definition is incompatible with `C.__eq__`
    input.py:24:12: error[unsupported-syntax] using the result of an `__eq__` that can return `NotImplemented` is not supported
    input.py:26:13: error[unsupported-type] `NotImplemented` has type NotImplementedType
    input.py:30:16: error[unsupported-syntax] using the result of an `__eq__` that can return `NotImplemented` is not supported
    input.py:33:16: error[unsupported-type] `NotImplemented` has type NotImplementedType
    input.py:38:40: error[unsupported-type] `NotImplemented` has type NotImplementedType
    input.py:40:9: error[incompatible-method-override] Invalid `__hash__` definition: Expected `(() -> int) | None`
    input.py:40:9: error[unsupported-syntax] `__hash__` with parameters other than the 1 that Python passes by position is not supported
    input.py:41:16: error[unsupported-syntax] calling the value of attribute `__hash__` is not supported yet
    input.py:41:16: error[not-callable] Object of type `None` is not callable
    input.py:47:7: error[unsupported-syntax] attribute `__eq__` is not supported yet
    input.py:47:22: error[unsupported-syntax] attribute `__eq__` is not supported yet
    input.py:47:45: error[unsupported-syntax] attribute `__hash__` is not supported yet
    input.py:47:45: error[not-callable] Object of type `None` is not callable
    input.py:48:5: error[unsupported-syntax] attribute `__eq__` is not supported yet
    input.py:52:29: error[unsupported-syntax] `__eq__` with a parameter of a type other than `object` is not supported
    input.py:57:29: error[unsupported-syntax] `__eq__` with a parameter of a type other than `object` is not supported
    ");
}

#[test]
fn ordering_methods() {
    let errors = report(indoc! {r#"
        class Result:
            def __lt__(self, other: "Result") -> int:
                return 1


        class Named:
            def __ne__(self, other: "Named") -> bool:
                return True


        class Calls:
            def __lt__(self, other: "Calls") -> bool:
                return True


        print(Calls().__lt__(Calls()), Calls.__lt__(Calls(), Calls()))
        f = Calls().__lt__


        class Narrow:
            def __lt__(self, other: int) -> bool:
                return True


        class Pair:
            def __gt__(self, other: "Pair") -> None:
                return NotImplemented


        print(Narrow() < Narrow(), Pair() > Pair())
        print(Narrow() < 1, 1 < Narrow())


        class Count:
            def __lt__(self) -> bool:
                return True


        class Static:
            @staticmethod
            def __le__(a: object, b: object) -> bool:
                return True


        class Super(Calls):
            def __lt__(self, other: "Calls") -> bool:
                return super().__lt__(other)


        print(Count() < Count(), Static() <= Static(), Super() < Super())
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:2:42: error[unsupported-syntax] `__lt__` that returns a type other than `bool` is not supported
    input.py:7:9: error[incompatible-method-override] Invalid override of method `__ne__`: Definition is incompatible with `object.__ne__`
    input.py:7:29: error[unsupported-syntax] `__ne__` with a parameter of a type other than `object` is not supported
    input.py:16:7: error[unsupported-syntax] attribute `__lt__` is not supported yet
    input.py:16:32: error[unsupported-syntax] attribute `__lt__` is not supported yet
    input.py:17:5: error[unsupported-syntax] attribute `__lt__` is not supported yet
    input.py:26:40: error[unsupported-syntax] `__gt__` that returns a type other than `bool` is not supported
    input.py:30:7: error[unsupported-operator] Operator `<` is not supported between two objects of type `Narrow`
    input.py:30:7: error[unsupported-syntax] a `<` that can call `Narrow.__lt__` with a type that it does not accept is not supported
    input.py:30:28: error[unsupported-syntax] a `>` that can call `Pair.__gt__` and get a type that the expression does not have is not supported
    input.py:31:21: error[unsupported-operator] Operator `<` is not supported between objects of type `Literal[1]` and `Narrow`
    input.py:35:9: error[unsupported-syntax] `__lt__` with parameters other than the 2 that Python passes by position is not supported
    input.py:41:9: error[unsupported-syntax] decorator on `__le__` is not supported
    input.py:50:7: error[unsupported-operator] Operator `<` is not supported between two objects of type `Count`
    input.py:50:26: error[unsupported-operator] Operator `<=` is not supported between two objects of type `Static`
    ");
}

#[test]
fn ordering_containers() {
    let errors = report(indoc! {r#"
        class Narrow:
            def __lt__(self, other: int) -> bool:
                return True


        class Left:
            def __lt__(self, other: "Left") -> bool:
                return True


        class Right:
            def __lt__(self, other: "Right") -> bool:
                return True


        def sort_union(items: list[Left | Right]) -> None:
            print(len(sorted(items)))


        print(len(sorted([Narrow(), Narrow()])), [Narrow()] < [Narrow()])


        class Uneven:
            def __lt__(self, other: "Uneven") -> bool:
                return True

            def __gt__(self, other: int) -> bool:
                return True

            def __le__(self, other: str) -> bool:
                return True


        print(max([Uneven(), Uneven()]), [Uneven()] <= [Uneven()], [Uneven()] > [Uneven()])


        def mixed(
            a: list[Left | int], b: list[tuple[Left, int]], c: list[list[Left] | list[int]]
        ) -> None:
            print(len(sorted(a)), len(sorted(b)), len(sorted(c)))


        def erased(a: list[Exception], b: list[object]) -> None:
            print(a < a, b < b)


        class Low(Exception):
            def __lt__(self, other: Exception) -> bool:
                return True


        def beside(a: list[Exception | int], b: list[tuple[Exception, int]]) -> None:
            print(a < a, b < b)


        class Listed:
            def __gt__(self, other: list[int]) -> bool:
                return True


        print(([],) < (Listed(),))
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:17:15: error[unsupported-operation] ordering `Left | Right` values with `sorted` is not supported
    input.py:20:11: error[unsupported-operation] ordering `Narrow` values with `sorted` is not supported
    input.py:20:42: error[unsupported-operation] ordering `list[Narrow]` values with `<` is not supported
    input.py:34:7: error[unsupported-operation] ordering `Uneven` values with `max` is not supported
    input.py:34:34: error[unsupported-operation] ordering `list[Uneven]` values with `<=` is not supported
    input.py:34:60: error[unsupported-operation] ordering `list[Uneven]` values with `>` is not supported
    input.py:40:15: error[unsupported-operation] ordering `Left | int` values with `sorted` is not supported
    input.py:40:31: error[unsupported-operation] ordering `tuple[Left, int]` values with `sorted` is not supported
    input.py:40:47: error[unsupported-operation] ordering `list[Left] | list[int]` values with `sorted` is not supported
    input.py:44:11: error[unsupported-operation] ordering `list[Exception]` values with `<` is not supported
    input.py:44:18: error[unsupported-operation] ordering `list[object]` values with `<` is not supported
    input.py:53:11: error[unsupported-operation] ordering `list[Exception | int]` values with `<` is not supported
    input.py:53:18: error[unsupported-operation] ordering `list[tuple[Exception, int]]` values with `<` is not supported
    input.py:61:8: error[unsupported-operation] ordering `list[Unknown] | Listed` values with `<` is not supported
    ");
}

#[test]
fn binary_methods() {
    let errors = report(indoc! {"
        class Left:
            def __add__(self, other: object) -> int:
                return 1


        class Right(Left):
            def __radd__(self, other: str) -> int:
                return 2


        class Plain:
            def __add__(self, other: 'Plain') -> 'Plain':
                return self


        class Sub(Plain):
            def __radd__(self, other: 'Plain') -> object:
                return other


        class Nothing:
            def __add__(self, other: 'Nothing') -> None:
                return NotImplemented


        class Named:
            def __add__(self, other: 'Named') -> int:
                return 1

            def __sub__(self, other: int) -> int | str:
                if other == 1:
                    return 'one'
                return NotImplemented


        def h(a: Left, b: Left) -> int:
            return a + b


        def g(p: Plain) -> Plain:
            return p + p


        print(Named().__add__(Named()), Named.__add__(Named(), Named()))
        print(Named().__add__, Nothing() + Nothing())
    "});
    insta::assert_snapshot!(errors, @"
    input.py:22:44: error[unsupported-syntax] `__add__` that can return `NotImplemented` and whose other results can be `None` or have no single type is not supported
    input.py:30:38: error[unsupported-syntax] `__sub__` that can return `NotImplemented` and whose other results can be `None` or have no single type is not supported
    input.py:37:12: error[unsupported-syntax] a `+` that can call `Right.__radd__` with a type that it does not accept is not supported
    input.py:41:12: error[unsupported-syntax] a `+` that can call `Sub.__radd__` and get a type that the expression does not have is not supported
    input.py:44:7: error[unsupported-syntax] attribute `__add__` is not supported yet
    input.py:44:33: error[unsupported-syntax] attribute `__add__` is not supported yet
    input.py:45:7: error[unsupported-syntax] attribute `__add__` is not supported yet
    ");
}

#[test]
fn text_formatting_of_objects() {
    let errors = report(indoc! {"
        class Plain:
            def __str__(self) -> str:
                return 'plain'


        class Formats(Plain):
            def __rmod__(self, other: str) -> str:
                return 'rmod'


        print('%s' % Plain())
        print('%s' % Formats())
        text = '%s'
        text %= Formats()
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:11:7: error[unsupported-operation] `%` between `Literal["%s"]` and `Plain` is not supported
    input.py:12:7: error[unsupported-operation] `%` between `Literal["%s"]` and `Formats` is not supported
    input.py:14:1: error[unsupported-operation] `%` between `Literal["%s"]` and `Formats` is not supported
    "#);
}

#[test]
fn unary_methods() {
    let errors = report(indoc! {"
        class Base:
            def __neg__(self) -> 'Base':
                return self

            def __abs__(self) -> int:
                return 1


        class Child(Base):
            def __neg__(self) -> int:
                return 1

            def __abs__(self) -> str:
                return 'child'


        def negate(b: Base) -> Base:
            return -b


        def size(b: Base) -> int:
            return abs(b)


        print(negate(Child()), size(Child()))
    "});
    insta::assert_snapshot!(errors, @"
    input.py:10:9: error[incompatible-method-override] Invalid override of method `__neg__`: Definition is incompatible with `Base.__neg__`
    input.py:13:9: error[incompatible-method-override] Invalid override of method `__abs__`: Definition is incompatible with `Base.__abs__`
    input.py:18:12: error[unsupported-syntax] a `-` that can call `Child.__neg__` and get a type that the expression does not have is not supported
    input.py:22:12: error[unsupported-syntax] the `abs()` call that can call `Child.__abs__` and get a type that the expression does not have is not supported
    ");
}

#[test]
fn a_repetition_must_have_the_type_of_the_expression() {
    let errors = report(indoc! {"
        class Count:
            def __index__(self) -> int:
                return 2

            def __mul__(self, other: list[int]) -> str:
                return NotImplemented


        print(Count() * [1])
    "});
    insta::assert_snapshot!(errors, @"input.py:9:7: error[unsupported-syntax] a `*` that can repeat a sequence and get a type that the expression does not have is not supported");
}

#[test]
fn protocol_methods() {
    let errors = report(indoc! {"
        class Size:
            def __len__(self) -> str:
                return 'size'


        class Contained:
            def __contains__(self, item: int, extra: int) -> bool:
                return True


        class Narrow:
            def __contains__(self, item: str) -> bool:
                return True


        class Staticky:
            @staticmethod
            def __bool__() -> bool:
                return True


        class Empty:
            pass


        class Calls:
            def __len__(self) -> int:
                return 0


        def check(narrow: Narrow, empty: Empty, calls: Calls) -> None:
            print(1 in narrow, 1 in empty, calls.__len__(), Calls.__len__(calls))
            print(2 in calls, bool(Staticky()))


        check(Narrow(), Empty(), Calls())
    "});
    insta::assert_snapshot!(errors, @"
    input.py:2:26: error[unsupported-syntax] `__len__` that returns a type other than `int` is not supported
    input.py:7:9: error[unsupported-syntax] `__contains__` with parameters other than the 2 that Python passes by position is not supported
    input.py:18:9: error[unsupported-syntax] `__bool__` with parameters other than the 1 that Python passes by position is not supported
    input.py:18:9: error[unsupported-syntax] decorator on `__bool__` is not supported
    input.py:32:11: error[unsupported-operator] Operator `in` is not supported between objects of type `Literal[1]` and `Narrow`
    input.py:32:11: error[unsupported-syntax] `in` that can call `Narrow.__contains__` with a type that it does not accept is not supported
    input.py:32:24: error[unsupported-operator] Operator `in` is not supported between objects of type `Literal[1]` and `Empty`
    input.py:32:24: error[unsupported-syntax] `in` on an object of `Empty`, which has no `__contains__` or `__iter__` is not supported
    input.py:32:36: error[unsupported-syntax] attribute `__len__` is not supported yet
    input.py:32:53: error[unsupported-syntax] attribute `__len__` is not supported yet
    input.py:33:11: error[unsupported-operator] Operator `in` is not supported between objects of type `Literal[2]` and `Calls`
    input.py:33:11: error[unsupported-syntax] `in` on an object of `Calls`, which has no `__contains__` or `__iter__` is not supported
    ");
}

#[test]
fn item_methods() {
    let errors = report(indoc! {"
        class Plain:
            def __getitem__(self, key: int) -> int:
                return key


        class Narrow:
            def __getitem__(self, key: str) -> int:
                return 0


        class Store:
            def __setitem__(self, key: int, value: int) -> None:
                pass


        class Remove:
            def __delitem__(self, key: int, extra: int) -> None:
                pass


        class Inherits(Plain):
            def __getitem__(self, key: int) -> int:
                return super().__getitem__(key)


        def check(plain: Plain, narrow: Narrow, store: Store, remove: Remove) -> None:
            print(plain[1:2], narrow[1], plain.__getitem__(1))
            store[1] = 'text'
            store[1:2] = [1]
            del remove[1]
            del plain[1:2]


        check(Plain(), Narrow(), Store(), Remove())
    "});
    insta::assert_snapshot!(errors, @r#"
    input.py:17:9: error[unsupported-syntax] `__delitem__` with parameters other than the 2 that Python passes by position is not supported
    input.py:27:11: error[invalid-argument-type] Method `__getitem__` of type `bound method Plain.__getitem__(key: int) -> int` cannot be called with key of type `slice[Literal[1], Literal[2], None]` on object of type `Plain`
    input.py:27:11: error[unsupported-syntax] `[]` that can call `Plain.__getitem__` with a type that it does not accept is not supported
    input.py:27:23: error[invalid-argument-type] Method `__getitem__` of type `bound method Narrow.__getitem__(key: str) -> int` cannot be called with key of type `Literal[1]` on object of type `Narrow`
    input.py:27:23: error[unsupported-syntax] `[]` that can call `Narrow.__getitem__` with a type that it does not accept is not supported
    input.py:27:34: error[unsupported-syntax] attribute `__getitem__` is not supported yet
    input.py:28:5: error[unsupported-syntax] `[]=` that can call `Store.__setitem__` with a type that it does not accept is not supported
    input.py:28:5: error[invalid-assignment] Invalid subscript assignment with key of type `Literal[1]` and value of type `Literal["text"]` on object of type `Store`
    input.py:29:5: error[unsupported-syntax] `[]=` that can call `Store.__setitem__` with a type that it does not accept is not supported
    input.py:29:5: error[invalid-assignment] Invalid subscript assignment with key of type `slice[Literal[1], Literal[2], None]` and value of type `list[int]` on object of type `Store`
    input.py:30:9: error[invalid-argument-type] Method `__delitem__` of type `bound method Remove.__delitem__(key: int, extra: int) -> None` cannot be called with key of type `Literal[1]` on object of type `Remove`
    input.py:31:9: error[not-subscriptable] Cannot delete subscript on object of type `Plain` with no `__delitem__` method
    "#);
}

#[test]
fn item_iteration_and_unpacking() {
    let errors = report(indoc! {"
        from collections.abc import Iterator


        class Box:
            def __getitem__(self, key: str) -> int:
                return 0


        def walk(box: Box) -> Iterator[int]:
            yield from box


        def check(box: Box) -> None:
            for item in box:
                print(item)
            first, second = box
            print([v for v in box], 1 in box)
            for [a, b] in [box]:
                print(a, b)
            (c, d), e = box, 1
            for f, g in [(1, 2), box]:
                print(f, g)


        def either(box: Box | list[int]) -> None:
            for item in box:
                print(item)
            print([*box])


        check(Box())
        either([1])
    "});
    insta::assert_snapshot!(errors, @"
    input.py:10:16: error[not-iterable] Object of type `Box` is not iterable
    input.py:10:16: error[unsupported-syntax] iterating over an object is not supported
    input.py:14:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:14:17: error[unsupported-syntax] iterating over an object is not supported
    input.py:16:21: error[not-iterable] Object of type `Box` is not iterable
    input.py:16:21: error[unsupported-syntax] iterating over an object is not supported
    input.py:16:21: error[unsupported-syntax] unpacking an object is not supported
    input.py:17:23: error[not-iterable] Object of type `Box` is not iterable
    input.py:17:23: error[unsupported-syntax] iterating over an object is not supported
    input.py:17:29: error[unsupported-operator] Operator `in` is not supported between objects of type `Literal[1]` and `Box`
    input.py:17:29: error[unsupported-syntax] `in` on an object of `Box`, which has no `__contains__` or `__iter__` is not supported
    input.py:18:19: error[not-iterable] Object of type `Box` is not iterable
    input.py:18:20: error[unsupported-syntax] unpacking an object is not supported
    input.py:20:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:20:17: error[unsupported-syntax] unpacking an object is not supported
    input.py:21:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:21:26: error[unsupported-syntax] unpacking an object is not supported
    input.py:26:17: error[not-iterable] Object of type `Box | list[int]` may not be iterable
    input.py:26:17: error[unsupported-syntax] iterating over an object is not supported
    input.py:28:13: error[not-iterable] Object of type `Box | list[int]` may not be iterable
    input.py:28:13: error[unsupported-syntax] iterating over an object is not supported
    ");
}

#[test]
fn unpacking_items_of_an_object_reports_objects() {
    let errors = report(indoc! {"
        from collections.abc import Iterator
        from typing import Generic, TypeVar

        T = TypeVar('T')


        class Box:
            def __getitem__(self, key: str) -> int:
                return 0


        class Boxes:
            def __iter__(self) -> Iterator[Box]:
                yield Box()


        class Steps:
            def __iter__(self) -> 'Steps':
                return self

            def __next__(self) -> Box:
                return Box()


        class Wrapped(Generic[T]):
            def __init__(self, item: T) -> None:
                self.item = item

            def __iter__(self) -> Iterator[T]:
                yield self.item


        class Pairs:
            def __iter__(self) -> Iterator[tuple[int, int]]:
                yield (1, 2)


        class MorePairs(Pairs):
            pass


        def check(boxes: Boxes, steps: Steps, wrapped: Wrapped[Box]) -> None:
            ((a, b),) = boxes
            for a, b in boxes:
                print(a, b)
            for a, b in steps:
                print(a, b)
            for a, b in wrapped:
                print(a, b)


        def accepted(pairs: Pairs, more: MorePairs, boxes: Boxes) -> None:
            ((a, b),) = pairs
            for a, b in more:
                print(a, b)
            (box,) = boxes
            print(box['a'])
    "});
    insta::assert_snapshot!(errors, @"
    input.py:43:6: error[unsupported-syntax] unpacking an object is not supported
    input.py:43:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:44:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:44:17: error[unsupported-syntax] unpacking an object is not supported
    input.py:46:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:46:17: error[unsupported-syntax] unpacking an object is not supported
    input.py:48:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:48:17: error[unsupported-syntax] unpacking an iterable whose elements ty does not give is not supported
    ");
}

#[test]
fn unpacking_elements_of_an_iterable_reports_objects() {
    let errors = report(indoc! {"
        class Box:
            def __getitem__(self, key: str) -> int:
                return 0


        def loop(boxes: list[Box]) -> None:
            for a, b in boxes:
                print(a, b)


        def nested(pair: tuple[Box, int]) -> None:
            (a, b), c = pair
            print(a, b, c)


        def pairs(table: dict[str, Box]) -> None:
            for k, (a, b) in table.items():
                print(k, a, b)
            for k, v in table.items():
                print(k, v)


        def comprehension(boxes: list[Box]) -> list[int]:
            return [a for a, b in boxes]


        class Source:
            def items(self) -> list[Box]:
                return [Box()]

            def values(self) -> list[Box]:
                return [Box()]

            def keys(self) -> list[tuple[int, int]]:
                return [(1, 2)]


        def methods(source: Source) -> None:
            for a, b in source.items():
                print(a, b)
            for a, b in source.values():
                print(a, b)
            for a, b in source.keys():
                print(a, b)


        class Safe:
            def items(self) -> list[tuple[str, tuple[int, int]]]:
                return [('a', (1, 2))]

            def values(self) -> list[tuple[int, int]]:
                return [(1, 2)]


        def either(table: dict[str, Box] | Safe, boxes: dict[str, tuple[int, int]] | Source) -> None:
            for k, (a, b) in table.items():
                print(k, a, b)
            for a, b in table.values():
                print(a, b)
            for a, b in boxes.values():
                print(a, b)


        def keys(table: dict[Box, int] | Source) -> None:
            for a, b in table.keys():
                print(a, b)


        class Keyed:
            def keys(self) -> dict[tuple[int, int], Box]:
                return {(1, 2): Box()}


        def accepted(keyed: Keyed, table: dict[tuple[int, int], Box]) -> None:
            for a, b in keyed.keys():
                print(a, b)
            for a, b in table.keys():
                print(a, b)
            for a, b in table:
                print(a, b)


        def rejected(table: dict[tuple[int, int], Box]) -> None:
            for a, b in table.values():
                print(a, b)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:7:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:7:17: error[unsupported-syntax] unpacking an object is not supported
    input.py:12:5: error[unsupported-syntax] unpacking an object is not supported
    input.py:12:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:17:12: error[unsupported-syntax] unpacking an object is not supported
    input.py:17:22: error[not-iterable] Object of type `Box` is not iterable
    input.py:24:27: error[not-iterable] Object of type `Box` is not iterable
    input.py:24:27: error[unsupported-syntax] unpacking an object is not supported
    input.py:39:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:39:17: error[unsupported-syntax] unpacking an object is not supported
    input.py:41:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:41:17: error[unsupported-syntax] unpacking an object is not supported
    input.py:56:12: error[unsupported-syntax] unpacking an object is not supported
    input.py:56:22: error[unsupported-union] `table` has union type dict[str, Box] | Safe where it needs one type
    input.py:56:22: error[not-iterable] Object of type `Box` is not iterable
    input.py:58:17: error[unsupported-union] `table` has union type dict[str, Box] | Safe where it needs one type
    input.py:58:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:58:17: error[unsupported-syntax] unpacking an object is not supported
    input.py:60:17: error[unsupported-union] `boxes` has union type dict[str, tuple[int, int]] | Source where it needs one type
    input.py:60:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:60:17: error[unsupported-syntax] unpacking an object is not supported
    input.py:65:17: error[unsupported-union] `table` has union type dict[Box, int] | Source where it needs one type
    input.py:65:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:65:17: error[unsupported-syntax] unpacking an object is not supported
    input.py:84:17: error[not-iterable] Object of type `Box` is not iterable
    input.py:84:17: error[unsupported-syntax] unpacking an object is not supported
    ");
}

#[test]
fn index_methods() {
    let errors = report(indoc! {"
        class Plain:
            pass


        class Fraction:
            def __index__(self) -> float:
                return 1.0


        class Named:
            def __index__(self) -> int:
                return 1


        def check(xs: list[int], plain: Plain, fraction: Fraction, named: Named) -> None:
            print(xs[plain], xs[fraction], xs[named.__index__()])


        check([1, 2], Plain(), Fraction(), Named())
    "});
    insta::assert_snapshot!(errors, @"
    input.py:6:28: error[unsupported-syntax] `__index__` that returns a type other than `int` is not supported
    input.py:16:11: error[invalid-argument-type] Method `__getitem__` of type `Overload[(i: SupportsIndex, /) -> int, (s: slice[SupportsIndex | None, SupportsIndex | None, SupportsIndex | None], /) -> list[int]]` cannot be called with key of type `Plain` on object of type `list[int]`
    input.py:16:11: error[dynamic-type] `xs[plain]` has type Unknown
    input.py:16:22: error[invalid-argument-type] Method `__getitem__` of type `Overload[(i: SupportsIndex, /) -> int, (s: slice[SupportsIndex | None, SupportsIndex | None, SupportsIndex | None], /) -> list[int]]` cannot be called with key of type `Fraction` on object of type `list[int]`
    input.py:16:22: error[dynamic-type] `xs[fraction]` has type Unknown
    input.py:16:39: error[unsupported-syntax] attribute `__index__` is not supported yet
    ");
}

#[test]
fn conversion_methods_report_their_types() {
    let errors = report(indoc! {"
        class Text:
            def __int__(self) -> str:
                return 'one'


        class Padded:
            def __round__(self, digits: int = 0) -> int:
                return digits


        class Named:
            def __format__(self, spec: str) -> int:
                return 1


        def convert(padded: Padded, named: Named) -> None:
            print(round(padded, 1), f'{named}')
    "});
    insta::assert_snapshot!(errors, @"
    input.py:2:26: error[unsupported-syntax] `__int__` that returns a type other than `int` is not supported
    input.py:12:9: error[incompatible-method-override] Invalid override of method `__format__`: Definition is incompatible with `object.__format__`
    input.py:12:40: error[unsupported-syntax] `__format__` that returns a type other than `str` is not supported
    ");
}

#[test]
fn slices_of_objects_with_wrong_key_type_are_rejected_in_every_target() {
    let errors = report(indoc! {"
        class Box:
            def __setitem__(self, key: int, value: object) -> None:
                pass


        def store(box: Box) -> None:
            a, *box[1:2] = [1, 2]
            [(box[2:3], a), a] = (1, 2), 3
            for box[3:4], a in [(1, 2)]:
                print(a)
    "});
    insta::assert_snapshot!(errors, @"
    input.py:7:9: error[unsupported-syntax] `[]=` that can call `Box.__setitem__` with a type that it does not accept is not supported
    input.py:7:9: error[invalid-assignment] Invalid subscript assignment with key of type `slice[Literal[1], Literal[2], None]` and value of type `list[int]` on object of type `Box`
    input.py:8:7: error[unsupported-syntax] `[]=` that can call `Box.__setitem__` with a type that it does not accept is not supported
    input.py:8:7: error[invalid-assignment] Invalid subscript assignment with key of type `slice[Literal[2], Literal[3], None]` and value of type `Literal[1]` on object of type `Box`
    input.py:9:9: error[unsupported-syntax] `[]=` that can call `Box.__setitem__` with a type that it does not accept is not supported
    input.py:9:9: error[invalid-assignment] Invalid subscript assignment with key of type `slice[Literal[3], Literal[4], None]` and value of type `Literal[1]` on object of type `Box`
    ");
}

#[test]
fn union_rejections() {
    let errors = report(indoc! {"
        class A:
            def __init__(self, x: int) -> None:
                self.x = x


        class B:
            def __init__(self, x: int) -> None:
                self.x = x


        def attr_none(v: A | B | None) -> int:
            return v.x


        def mixed(v: A | str) -> int:
            return v.x


        def classes(v: type[A] | type[B]) -> int:
            return 0


        def type_variable[X](v: X | A) -> int:
            return v.x


        def identity(v: A | int, w: A | int) -> bool:
            return v is w
    "});
    insta::assert_snapshot!(errors, @"
    input.py:12:12: error[unsupported-union] `v` has union type A | B | None where it needs one type
    input.py:12:12: error[missing-union-attribute] Attribute `x` is not defined on `None` in union `A | B | None`
    input.py:16:12: error[unsupported-union] `v` has union type A | str where it needs one type
    input.py:16:12: error[missing-union-attribute] Attribute `x` is not defined on `str` in union `A | str`
    input.py:24:12: error[unsupported-union] `v` has union type X@type_variable | A where it needs one type
    input.py:24:12: error[missing-union-attribute] Attribute `x` is not defined on `X@type_variable` in union `X@type_variable | A`
    input.py:28:12: error[unsupported-syntax] identity comparison where neither operand is known to be an object, a class or `None` is not supported yet
    ");
}

#[test]
fn union_protocols_stay_rejected_where_a_member_lacks_them() {
    let errors = report(indoc! {"
        from collections.abc import Iterator


        class Iter:
            def __iter__(self) -> Iterator[int]:
                yield 1


        class StrKey:
            def __getitem__(self, i: str) -> int:
                return 0


        class NoIter:
            def __getitem__(self, i: object) -> int:
                return 0


        class Keyed:
            def __getitem__(self, i: int) -> int:
                return 0


        def loop(x: Iter | StrKey) -> None:
            for item in x:
                print(item)


        def cut(x: Keyed | NoIter) -> int:
            return x[1:2]
    "});
    insta::assert_snapshot!(errors, @"
    input.py:25:17: error[not-iterable] Object of type `Iter | StrKey` may not be iterable
    input.py:25:17: error[unsupported-syntax] iterating over an object is not supported
    input.py:30:12: error[invalid-argument-type] Method `__getitem__` of type `bound method Keyed.__getitem__(i: int) -> int` cannot be called with key of type `slice[Literal[1], Literal[2], None]` on object of type `Keyed`
    input.py:30:12: error[unsupported-syntax] `[]` that can call `Keyed.__getitem__` with a type that it does not accept is not supported
    ");
}

#[test]
fn descriptor_mutations_on_classes_are_rejected() {
    let errors = report(indoc! {"
        class Desc:
            def __get__(self, instance: object | None, owner: type) -> int:
                return 1


        class Box:
            x = Desc()


        Box.x = Desc()
        del Box.x
    "});
    insta::assert_snapshot!(errors, @"
    input.py:10:1: error[unsupported-syntax] replacing or deleting descriptor `x` on a class is not supported yet
    input.py:11:5: error[unsupported-syntax] replacing or deleting descriptor `x` on a class is not supported yet
    ");
}

#[test]
fn unsupported_method_replacements_are_rejected() {
    let errors = report(indoc! {"
        class Base:
            def m(self, x: int) -> int:
                return x

            @staticmethod
            def s(x: int) -> int:
                return x


        class Sub(Base):
            pass


        def wrong(self: Base, x: str) -> str:
            return x


        def ok(self: Base, x: int) -> int:
            return x + 1


        def static_fn(x: int) -> int:
            return x + 1


        Base.m = wrong
        del Base.m
        Sub.m = ok
        Base.s = static_fn
    "});
    insta::assert_snapshot!(errors, @"
    input.py:26:1: error[invalid-assignment] Object of type `def wrong(self: Base, x: str) -> str` is not assignable to attribute `m` of type `(self, x: int) -> int`
    input.py:27:5: error[unsupported-syntax] deleting the method `m` is not supported yet
    input.py:28:1: error[unsupported-syntax] replacing the method `m` is not supported yet
    input.py:29:1: error[invalid-assignment] Object of type `def static_fn(x: int) -> int` is not assignable to attribute `s` of type `def s(x: int) -> int`
    input.py:29:1: error[unsupported-syntax] replacing the method `s` is not supported yet
    ");
}

#[test]
fn unsupported_metaclass_constructs_are_rejected() {
    let errors = report(indoc! {r#"
        class MetaA(type):
            @classmethod
            def __prepare__(cls, name: str, bases: tuple[type, ...]) -> dict[str, object]:
                return {}


        class MetaB(type):
            pass


        class A(metaclass=MetaA):
            pass


        class B(metaclass=MetaB):
            pass


        class Conflict(A, B):
            pass


        class NotAMeta:
            pass


        class Bad(metaclass=NotAMeta):
            pass


        dyn = MetaB("Dyn", (), {})
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:3:9: error[unsupported-syntax] method `__prepare__` is not supported yet
    input.py:3:9: error[incompatible-method-override] Invalid override of method `__prepare__`: Definition is incompatible with `type.__prepare__`
    input.py:19:1: error[conflicting-metaclass] The metaclass of a derived class (`Conflict`) must be a subclass of the metaclasses of all its bases, but `MetaA` (metaclass of base class `A`) and `MetaB` (metaclass of base class `B`) have no subclass relationship
    input.py:19:7: error[unsupported-syntax] metaclass conflict between bases is not supported
    input.py:27:11: error[unsupported-syntax] metaclass other than `type` or a class that inherits from `type` is not supported yet
    input.py:31:7: error[unsupported-syntax] creating a class dynamically by calling a metaclass is not supported
    ");
}
