from collections.abc import Callable


class Base:
    name = "base"

    def __call__(self, number: int) -> str:
        return f"base {number}"

    def method(self, number: int) -> str:
        return f"method {number}"


class Derived(Base):
    name = "derived"


class Other:
    name = 3

    def __call__(self, number: int) -> int:
        return number

    def method(self, number: int) -> int:
        return -number


def text(number: int) -> str:
    return str(number)


def negate(number: int) -> int:
    return -number


class Slot:
    def __init__(self) -> None:
        self.cls: type[Base] | type[Other] = Base
        self.base: type[Base] = Base
        self.error: type[ValueError] | type[KeyError] = ValueError
        self.function: Callable[[int], str] | Callable[[int], int] = text
        self.item: Base | Other = Base()


def change(slot: Slot) -> None:
    slot.cls = Other
    slot.base = Base
    slot.error = KeyError
    slot.function = negate
    slot.item = Other()


def calls_a_class(slot: Slot) -> None:
    slot.cls = Base
    change(slot)
    print(slot.cls()(1))


def reads_through_a_class(slot: Slot) -> None:
    slot.base = Derived
    change(slot)
    print(slot.base.name)


def tests_for_a_class(slot: Slot, item: Base | Other) -> None:
    slot.cls = Base
    change(slot)
    if isinstance(item, slot.cls):
        print(item.name)


def catches_a_class(slot: Slot) -> None:
    slot.error = ValueError
    change(slot)
    try:
        raise KeyError("key")
    except slot.error as error:
        print(error)


def calls_a_function(slot: Slot) -> None:
    slot.function = text
    change(slot)
    print(slot.function(2))


def holds_a_function(slot: Slot) -> None:
    slot.function = text
    change(slot)
    function = slot.function
    print(function(3))


def calls_an_object(slot: Slot) -> None:
    slot.item = Base()
    change(slot)
    print(slot.item(4))


def holds_a_method(slot: Slot) -> None:
    slot.item = Base()
    change(slot)
    method = slot.item.method
    print(method(5))


def reads_the_class_of_an_object(slot: Slot) -> None:
    slot.item = Base()
    change(slot)
    print(type(slot.item).name)


calls_a_class(Slot())
reads_through_a_class(Slot())
tests_for_a_class(Slot(), Other())
catches_a_class(Slot())
calls_a_function(Slot())
holds_a_function(Slot())
calls_an_object(Slot())
holds_a_method(Slot())
reads_the_class_of_an_object(Slot())
