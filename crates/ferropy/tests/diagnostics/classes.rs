use indoc::indoc;

use crate::report;

#[test]
fn class_statements() {
    let errors = report(indoc! {"
        class Base:
            x = 1


        class Derived(Base):
            pass


        class MyError(ValueError):
            pass


        class Meta(type):
            pass


        class WithMeta(metaclass=Meta):
            pass


        class Generic1[T]:
            pass


        def deco(c: type) -> type:
            return c


        @deco
        class Decorated:
            pass


        if Base.x:

            class InBlock:
                pass


        def f() -> None:
            class InFunction:
                pass


        class Outer:
            class Inner:
                pass


        class Base:
            pass
    "});
    insta::assert_snapshot!(errors, @"
    input.py:5:15: error[unsupported-syntax] class with a base class is not supported yet
    input.py:9:15: error[unsupported-syntax] class with a base class is not supported yet
    input.py:13:12: error[unsupported-syntax] class with a base class is not supported yet
    input.py:17:16: error[unsupported-syntax] keyword argument of a class is not supported yet
    input.py:21:15: error[unsupported-syntax] type parameter list is not supported
    input.py:25:13: error[unsupported-type] `type` has type type
    input.py:25:22: error[unsupported-type] `type` has type type
    input.py:29:1: error[unsupported-syntax] class decorator is not supported yet
    input.py:36:11: error[unsupported-syntax] class defined in a block is not supported yet
    input.py:41:11: error[unsupported-syntax] class defined in a function is not supported yet
    input.py:46:11: error[unsupported-syntax] class defined in a class is not supported yet
    input.py:50:7: error[unsupported-syntax] redefinition of `Base` is not supported
    ");
}

#[test]
fn class_bodies() {
    let errors = report(indoc! {r#"
        class Dunder:
            def __eq__(self, other: object) -> bool:
                return True

            def __len__(self) -> int:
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
    input.py:2:9: error[unsupported-syntax] method `__eq__` is not supported yet
    input.py:2:29: error[unsupported-type] `object` has type object
    input.py:5:9: error[unsupported-syntax] method `__len__` is not supported yet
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
    input.py:13:5: error[unsupported-syntax] method `m` as a value is not supported yet
    input.py:14:5: error[unsupported-syntax] property `p` as a value is not supported yet
    input.py:15:7: error[unsupported-syntax] attribute `__dict__` is not supported yet
    input.py:15:19: error[unsupported-syntax] attribute `__class__` is not supported yet
    input.py:15:32: error[unsupported-syntax] attribute `__name__` is not supported yet
    input.py:16:5: error[unsupported-type] `Base` has type <class 'Base'>
    input.py:17:5: error[unsupported-syntax] deleting the class attribute `x` is not supported
    input.py:18:1: error[invalid-assignment] Object of type `Literal[3]` is not assignable to attribute `m` of type `() -> int`
    input.py:18:1: error[unsupported-syntax] replacing the method `m` is not supported yet
    input.py:19:1: error[missing-attribute] Unresolved attribute `y` on type `<class 'Base'>`.
    input.py:19:1: error[unsupported-syntax] attribute `y` of a class whose body does not assign it is not supported yet
    input.py:20:6: error[unsupported-syntax] method `m` as a value is not supported yet
    input.py:21:1: error[invalid-assignment] Cannot assign to read-only property `p` on object of type `Base`: Attempted assignment to `Base.p` here
    input.py:26:19: error[unsupported-type] `len` has type def len(obj: Sized, /) -> int
    input.py:33:12: error[unsupported-union] `v` has union type Base | Two where it needs one type
    input.py:37:12: error[unsupported-union] `v` has union type Base | None where it needs one type
    input.py:37:12: error[missing-union-attribute] Attribute `m` is not defined on `None` in union `Base | None`
    input.py:40:7: error[unsupported-type] `type(b)` has type type[Base]
    input.py:40:7: error[unsupported-syntax] identity comparison with a value other than `None` is not supported yet
    input.py:40:18: error[unsupported-type] `Base` has type <class 'Base'>
    input.py:41:15: error[unsupported-syntax] identity comparison with a value other than `None` is not supported yet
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

            def run(self) -> None:
                self.done = True
                self.best = 3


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
            flag.best = 1
            flag.run()
            if number == flag.best:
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
    input.py:14:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:24:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:31:8: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:41:14: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
    input.py:49:22: error[unsupported-operation] test that ty decides from the last assignment to an attribute or item, which a call could change, is not supported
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
    input.py:18:5: error[unsupported-syntax] decorator is not supported yet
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
                        print(self.next.count, self.count)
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
