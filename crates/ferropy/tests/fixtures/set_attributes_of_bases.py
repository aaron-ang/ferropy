from collections.abc import Callable, Iterator
from typing import Generic, TypeVar

T = TypeVar("T")


class Box(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item

    def put(self, name: str, item: T) -> None:
        setattr(self, name, item)

    def get(self) -> T:
        return self.item


class Base:
    def __init__(self) -> None:
        self.__secret = 1
        self.cb: Callable[[int], int] = lambda v: v + 1
        self.pair: tuple[int, int] = (1, 2)
        self.maybe: str | int | None = None
        self.real = 1.0

    def fill(self, **values: object) -> None:
        for name, value in values.items():
            setattr(self, name, value)

    def secret(self) -> int:
        return self.__secret

    def names(self, names: list[str]) -> Iterator[bool]:
        for name in names:
            yield hasattr(self, name)

    def _get(self) -> float:
        return self.real

    def _set(self, value: float) -> None:
        self.real = value * 2


class Child(Base):
    extra = "class"

    def shout(self) -> str:
        return "shout"


class Noisy:
    def __init__(self, owner: Base) -> None:
        self.owner = owner

    def __del__(self) -> None:
        print("bye", hasattr(self.owner, "slot"))
        setattr(self.owner, "slot2", 1)


def double(v: int) -> int:
    return v * 2


def show(b: Base) -> None:
    if hasattr(b, "extra"):
        print("extra", b.extra)
    else:
        print("plain", b.secret())
    if hasattr(b, "shout"):
        print("shouts")


box = Box(3)
box.put("item", 4)
print(box.get())
box.put("other", 5)
print(hasattr(box, "other"))
texts = Box("a")
setattr(texts, "item", "b")
print(texts.get())
b = Base()
b.fill(real=3, cb=double, maybe="m", pair=(3, 4), free=[1, 2])
print(b.real, b.cb(4), b.maybe, b.pair, hasattr(b, "free"))
setattr(b, "__secret", 5)
print(b.secret(), hasattr(b, "__secret"), hasattr(b, "_Base__secret"))
setattr(b, "_Base__secret", 6)
print(b.secret())
print(list(b.names(["free", "none", "real", "secret"])))
print([hasattr(b, n) for n in ("free", "x")])
show(b)
show(Child())
c = Child()
setattr(c, "extra", "mine")
show(c)
print(Child.extra)
delattr(c, "extra")
show(c)
setattr(b, "slot", Noisy(b))
setattr(b, "slot", 1)
print(hasattr(b, "slot2"))
setattr(b, "slot", Noisy(b))
delattr(b, "slot")
try:
    delattr(b, "slot")
except AttributeError as error:
    print(type(error).__name__)
for bad in ("secret", "names"):
    print(hasattr(b, bad))
