import asyncio


class Slots:
    __slots__ = ("a",)
    kind = "k"

    def __init__(self) -> None:
        self.a = 1

    def go(self) -> int:
        return 1

    @property
    def ro(self) -> int:
        return 1


class Open(Slots):
    pass


class Eq:
    def __init__(self, n: int) -> None:
        self.n = n

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Eq) and self.n == other.n

    def __call__(self) -> int:
        return self.n


class Meter:
    def __init__(self) -> None:
        self._v = 0.0

    @property
    def v(self) -> float:
        return self._v

    @v.setter
    def v(self, value: float) -> None:
        self._v = value + 1

    @property
    def late(self) -> int:
        return self.missing

    def fill(self) -> None:
        self.missing = 1


def kind(o: Slots, names: list[str]) -> list[str]:
    out: list[str] = []
    for name in names:
        try:
            setattr(o, name, 5)
            out.append("set " + name)
        except (AttributeError, TypeError, NotImplementedError) as error:
            out.append(type(error).__name__ + " " + name)
    return out


async def later(o: Open) -> bool:
    await asyncio.sleep(0)
    setattr(o, await word("deep"), await word("v"))
    return hasattr(o, await word("deep"))


async def word(text: str) -> str:
    await asyncio.sleep(0)
    return text


print(kind(Slots(), ["a", "zz", "ro", "go"]))
print(kind(Open(), ["a", "zz", "ro"]))
print(asyncio.run(later(Open())))
m = Meter()
setattr(m, "v", 2)
print(m.v, hasattr(m, "late"))
m.fill()
print(hasattr(m, "late"))
try:
    setattr(m, "late", 1)
except AttributeError:
    print("no setter")
e = Eq(1)
setattr(e, "tag", 1)
print(e == Eq(1), hasattr(e, "__call__"), e())
objects = [Open(), Open()]
for index, item in enumerate(objects):
    setattr(item, f"f{index}", index)
print([hasattr(item, "f1") for item in objects])
setattr(objects[0], "a", len(objects))
print(objects[0].a)
