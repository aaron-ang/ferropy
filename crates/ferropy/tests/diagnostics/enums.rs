use indoc::indoc;

use crate::report;

#[test]
fn bodies_of_enums() {
    let errors = report(indoc! {r#"
        from __future__ import annotations

        from dataclasses import dataclass
        from enum import Enum, Flag, IntEnum, StrEnum, auto, unique


        def one() -> int:
            return 1


        class Empty(Enum):
            pass


        class Values(Enum):
            A = one()
            B = [1]
            C = 1
            D = 1.0
            E = auto()
            F = C
            G: int = 7
            H, I = 8, 9
            _J = 10
            _ignore_ = ["K"]
            value = 11


        class Methods(Enum):
            A = 1

            def __init__(self, number: int) -> None:
                self.number = number

            @property
            def name(self) -> str:
                return "a"

            def _missing_(self) -> None:
                pass

            def text(self) -> str:
                return super().__str__()


        @unique
        class Repeated(Enum):
            A = 1
            B = 1


        class Floats(Enum):
            A = 1000000000000000128
            B = 1.0000000000000001e18
            C = 1.0


        @dataclass
        class Data(Enum):
            A = 1


        class Text(str, Enum):
            A = "a"


        class Number(IntEnum):
            A = 1


        class Word(StrEnum):
            A = "a"


        class Bits(Flag):
            A = 1


        class Base(Enum):
            def text(self) -> str:
                return self.name


        class Derived(Base):
            A = 1
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:4:24: error[unsupported-syntax] `enum.Flag` is not supported yet
    input.py:4:30: error[unsupported-syntax] `enum.IntEnum` is not supported yet
    input.py:4:39: error[unsupported-syntax] `enum.StrEnum` is not supported yet
    input.py:11:7: error[unsupported-syntax] enum without members is not supported yet
    input.py:16:9: error[unsupported-syntax] enum member whose value ty cannot determine is not supported yet
    input.py:17:9: error[unsupported-syntax] enum member whose value ty cannot determine is not supported yet
    input.py:19:5: error[unsupported-syntax] enum member `D` that ty does not take for an alias of `C` is not supported
    input.py:20:9: error[unsupported-syntax] `auto` after an enum member with another value is not supported yet
    input.py:21:9: error[unsupported-syntax] reading the enum member `C` in the class body is not supported
    input.py:22:5: error[unsupported-syntax] statement in the body of an enum other than a method or `NAME = value` is not supported yet
    input.py:22:8: warning[invalid-enum-member-annotation] Type annotation on enum member `G` is not allowed
    input.py:23:5: error[unsupported-syntax] class body statement other than an assignment to a name is not supported
    input.py:23:5: error[unsupported-syntax] statement in the body of an enum other than a method or `NAME = value` is not supported yet
    input.py:24:5: error[unsupported-syntax] binding `_J` in the body of an enum is not supported yet
    input.py:25:5: error[unsupported-syntax] binding `_ignore_` in the body of an enum is not supported yet
    input.py:26:5: error[unsupported-syntax] binding `value` in the body of an enum is not supported yet
    input.py:29:7: error[unsupported-syntax] enum whose attributes the program sets or deletes is not supported yet
    input.py:32:9: error[unsupported-syntax] method `__init__` of an enum is not supported yet
    input.py:33:9: error[unsupported-syntax] attribute `number` of an enum member is not supported yet
    input.py:36:9: error[unsupported-syntax] method `name` of an enum is not supported yet
    input.py:39:9: error[unsupported-syntax] method `_missing_` of an enum is not supported yet
    input.py:39:9: error[incompatible-method-override] Invalid override of method `_missing_`: Definition is incompatible with `Enum._missing_`
    input.py:43:16: error[unsupported-syntax] `super` or `__class__` in an enum is not supported yet
    input.py:46:1: error[unsupported-syntax] `unique` on an enum with an alias is not supported
    input.py:54:5: error[unsupported-syntax] enum member `B` that ty does not take for an alias of `A` is not supported
    input.py:59:7: error[unsupported-syntax] dataclass that is an enum is not supported yet
    input.py:59:7: error[invalid-dataclass] Enum class `Data` cannot be decorated with `@dataclass`
    input.py:63:12: error[unsupported-syntax] base class from outside the program is not supported yet
    input.py:63:17: error[unsupported-syntax] base class from outside the program is not supported yet
    input.py:67:14: error[unsupported-syntax] base class from outside the program is not supported yet
    input.py:71:12: error[unsupported-syntax] base class from outside the program is not supported yet
    input.py:75:12: error[unsupported-syntax] base class from outside the program is not supported yet
    input.py:79:7: error[unsupported-syntax] enum without members is not supported yet
    input.py:84:7: error[unsupported-syntax] class that inherits from an enum of the program is not supported yet
    ");
}

#[test]
fn uses_of_enums() {
    let errors = report(indoc! {r#"
        from __future__ import annotations

        from enum import Enum


        class Color(Enum):
            RED = 1
            GREEN = 2


        def show(value: object, member: Enum, color: Color) -> None:
            print(value in Color, 1 in Color, isinstance(value, Enum))
            print(color.GREEN, color._value_, color.__class__)


        print(Color.__members__, Color._member_map_, Enum)
        print(getattr(Color, "RED"), getattr(Color.RED, "value"))
        print(Color(), Color(value=1), Color(*[1]))
        Color("Shade", "DARK LIGHT")
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:11:33: error[unsupported-type] `Enum` has type Enum
    input.py:12:11: error[unsupported-operation] `in` on an enum for a value that ty does not type as its member is not supported yet
    input.py:12:27: error[unsupported-operation] `in` on an enum for a value that ty does not type as its member is not supported yet
    input.py:12:57: error[unsupported-syntax] `isinstance` with a value other than a class or a tuple is not supported yet
    input.py:13:11: error[unsupported-syntax] reading the enum member `GREEN` through another member is not supported
    input.py:13:24: error[unsupported-syntax] attribute `_value_` of an enum member is not supported yet
    input.py:13:39: error[unsupported-syntax] attribute `__class__` of an enum member is not supported yet
    input.py:16:7: error[unsupported-syntax] attribute `__members__` is not supported yet
    input.py:16:26: error[unsupported-syntax] attribute `_member_map_` of a class whose body does not assign it is not supported yet
    input.py:16:46: error[unsupported-type] `Enum` has type <class 'Enum'>
    input.py:17:7: error[unsupported-operation] `getattr` with a literal name is not supported yet
    input.py:17:30: error[unsupported-operation] `getattr` with a literal name is not supported yet
    input.py:18:7: error[unsupported-operation] calling an enum with anything but one positional argument is not supported yet
    input.py:18:16: error[unsupported-operation] calling an enum with anything but one positional argument is not supported yet
    input.py:18:32: error[unsupported-operation] calling an enum with an unpacked argument is not supported yet
    input.py:19:1: error[unsupported-operation] calling an enum with anything but one positional argument is not supported yet
    ");
}

#[test]
fn changes_of_enums() {
    let errors = report(indoc! {r#"
        from enum import Enum


        class Color(Enum):
            RED = 1

            def rename(self) -> None:
                self.label = "red"


        class Size(Enum):
            BIG = 1


        class Shape(Enum):
            ROUND = 1


        Size.BIG = 2
        setattr(Shape.ROUND, "label", "round")
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:4:7: error[unsupported-syntax] enum whose attributes the program sets or deletes is not supported yet
    input.py:8:9: error[unsupported-syntax] attribute `label` of an enum member is not supported yet
    input.py:11:7: error[unsupported-syntax] enum whose attributes the program sets or deletes is not supported yet
    input.py:15:7: error[unsupported-syntax] enum whose attributes the program sets or deletes is not supported yet
    input.py:19:1: error[invalid-assignment] Cannot assign to attribute `BIG` on type `<class 'Size'>`
    ");
}

// `EnumType.__call__` takes other arguments on each release.
#[test]
fn calls_of_values_that_can_be_enums() {
    let errors = report(indoc! {r#"
        from collections.abc import Callable
        from enum import Enum


        class Color(Enum):
            RED = 1


        def unknown(call: Callable[..., object], kind: type, color: type[Color]) -> None:
            print(call(1), kind(1), color(1))
            print(call(1, 2), call(1, module="m"), call(value=1), call(*[1]), call(**{}))
            print(kind(1, 2), color(1, module="m"), list(map(call, [1], [2])))
            print(list(map(call, *[[1], [2]])), list(map(call, [1])))


        def known(call: Callable[[int], Color], numbers: list[int]) -> None:
            print(call(1), call(*numbers))


        def two(call: Callable[[int, int], object]) -> object:
            return call(1, 2)


        def converted(call: Callable[..., object]) -> None:
            stored: Callable[[int, int], object] = call
            print(two(call), stored(1, 2))


        class Pair:
            def __init__(self, left: int, right: int) -> None:
                self.total = left + right

            def add(self, left: int, right: int) -> int:
                return self.total + left + right


        def add(left: int, right: int) -> int:
            return left + right


        def certain(pair: tuple[int, int]) -> None:
            print(add(*pair), Pair(*pair).add(*pair))
            print(two(add), two(Pair), two(Pair(1, 2).add), two(lambda left, right: left))


        def forward[**P, R](call: Callable[P, R], *args: P.args, **kwargs: P.kwargs) -> R:
            return call(*args, **kwargs)


        unknown(Color, Color, Color)
        known(Color, [1])
        converted(Color)
        certain((1, 2))
        print(forward(Color, 1))
    "#});
    insta::assert_snapshot!(errors, @"
    input.py:11:11: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:11:23: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:11:44: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:11:59: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:11:71: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:12:11: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:12:23: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:12:54: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:13:20: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:17:20: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:26:15: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:26:22: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    input.py:47:12: error[unsupported-operation] calling a value that can be an enum with anything but one positional argument is not supported yet
    ");
}
