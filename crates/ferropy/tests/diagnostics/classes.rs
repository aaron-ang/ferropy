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
