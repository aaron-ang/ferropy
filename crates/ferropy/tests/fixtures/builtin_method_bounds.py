from collections.abc import Callable


class S:
    def __index__(self) -> int:
        print("sub")
        return 0


class T:
    def __index__(self) -> int:
        print("start")
        return 0


class E:
    def __index__(self) -> int:
        print("end")
        return 4


class Bad:
    def __index__(self) -> int:
        print("bad")
        raise KeyError("bad")


def show(function: Callable[..., object], *args: object) -> None:
    try:
        print(function(*args))
    except (TypeError, ValueError, LookupError) as error:
        print(type(error).__name__)


def find(start: int | T) -> int:
    held = b"abca".find
    return held(S(), start)


def plain(start: int | T) -> int:
    held = b"abca".find
    return held(b"a", start)


def optional(start: T | None) -> int:
    held = b"abca".find
    return held(b"b", start)


print(find(T()), find(1), plain(T()), plain(1), optional(None), optional(T()))
data = b"abca"
for function in [data.find, data.rfind, data.index, data.rindex, data.count]:
    for sub in [b"a", 97, S(), 300, "a", None, True, 1.5]:
        show(function, sub)
        show(function, sub, T())
        show(function, sub, T(), E())
        show(function, sub, None, E())
        show(function, sub, 1, None)
        show(function, sub, Bad(), E())
        show(function, sub, "x", E())
for function in [data.startswith, data.endswith]:
    for affix in [b"a", (b"x", b"a"), "a", 97, (1,)]:
        show(function, affix)
        show(function, affix, T(), E())
        show(function, affix, None, E())
        show(function, affix, T(), Bad())
        show(function, affix, 1.5)
print(list(map(data.find, [b"a", b"b"], [T(), T()])))
print(list(map(data.find, [97, 98], [None, 1])))
