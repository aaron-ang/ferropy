from typing import Generic, TypeVar

T = TypeVar("T")


class Field:
    name = ""
    owner: type | None = None

    def __init__(self, default: int = 0) -> None:
        self.default = default

    def __set_name__(self, owner: type, name: str) -> None:
        print("field", owner.__name__, name, self.default)
        self.name = name
        self.owner = owner


class Sub(Field):
    def __set_name__(self, owner: type, name: str) -> None:
        super().__set_name__(owner, name + "!")
        print("sub done")


class Quiet:
    pass


class Loud(Quiet):
    def __set_name__(self, owner: type[object], name: str) -> None:
        print("loud", owner.__name__, name)


class Typed(Generic[T]):
    def __init__(self, value: T) -> None:
        self.value = value

    def __set_name__(self, owner: object, name: str) -> None:
        print("typed", name, self.value)


def pick(n: int) -> Field | Loud:
    return Field(n) if n else Loud()


shared = Field(7)


class Base:
    def __init_subclass__(cls) -> None:
        print("init", cls.__name__, [n for n in ("a", "b")])


class Model(Base):
    first = Field(1)
    __private = Sub(2)
    quiet: Quiet = Loud()
    plain = Quiet()
    number = 3
    items = [Field(9)]
    typed = Typed("t")
    maybe: Field | None = Field(4)
    nothing: Field | None = None
    general: object = Field(5)
    either = pick(0)
    other = pick(1)
    again = shared

    def show(self) -> str:
        return self.__private.name


print(Model.first.name, Model.first.owner is Model, Model().show(), shared.name)


class Another:
    renamed = shared


print(shared.name)


class Swap:
    def __set_name__(self, owner: type["Swapped"], name: str) -> None:
        print(name, self is owner.first, self is owner.second)
        if name == "first":
            owner.second = self


class Swapped:
    first = Swap()
    second = Swap()


print(Swapped.first is Swapped.second)
