from collections.abc import Callable


class Index:
    def __init__(self, value: int) -> None:
        self.value = value

    def __index__(self) -> int:
        print("index", self.value)
        return self.value


def held(function: Callable[..., object], *args: object) -> None:
    try:
        print(repr(function(*args)))
    except (TypeError, ValueError, OverflowError, LookupError) as error:
        print(type(error).__name__)


text = "a,b;c a,b"
for function in [text.find, text.rfind, text.index, text.rindex, text.count]:
    held(function, "a")
    held(function, "a", Index(1))
    held(function, "a", Index(1), Index(9))
    held(function, "a", None, Index(3))
    held(function, 1)
    held(function, "zz")
held(text.split, ",")
held(text.split, None)
held(text.split, 3)
held(text.partition, ",")
held(text.rpartition, ";")
held(text.upper)
held(text.upper, 1)
held(text.title)
held(text.isalpha)
held(text.strip)
held(text.strip, "ab")
held(text.strip, None)
held(text.strip, 4)
held(text.lstrip, "a,")
held(text.join, ["x", "y"])
held(text.join, 3)
held(text.replace, "a", "z")
held(text.replace, "a", "z", Index(1))
held(text.replace, "a", 3)
held(text.startswith, "a")
held(text.startswith, ("z", "a"))
held(text.startswith, 3)
held(text.endswith, "b", Index(0), Index(3))
held(text.center, 20)
held(text.center, Index(20), "*")
held(text.zfill, Index(12))
held(text.ljust, "q")
held(text.removeprefix, "a,")
held(text.removesuffix, "b")
print(list(map(text.find, ["a", "b", "c"])))
print(list(map(",".join, [["a", "b"], ["c"]])))
print(sorted(["b", "a"], key="ab".index))
