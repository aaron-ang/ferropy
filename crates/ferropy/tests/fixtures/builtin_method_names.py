from collections.abc import Callable


def held(function: Callable[..., object], *args: object, **named: object) -> None:
    try:
        print(repr(function(*args, **named)))
    except (TypeError, ValueError, LookupError, OverflowError) as error:
        print(type(error).__name__)


text = ",".join(["a", "b c", "d"])
for function in [text.split, text.rsplit]:
    held(function)
    held(function, ",")
    held(function, None, 1)
    held(function, sep=",")
    held(function, maxsplit=1)
    held(function, ",", maxsplit=1)
    held(function, maxsplit=1, sep=",")
    held(function, ",", sep=",")
    held(function, 1)
    held(function, "", 1)
    held(function, maximum=1)
    held(function, ",", 1, 2)
held("a\nb".splitlines)
held("a\nb".splitlines, True)
held("a\nb".splitlines, keepends=1)
held("a\tb".expandtabs)
held("a\tb".expandtabs, 2)
held("a\tb".expandtabs, tabsize=3)
held(text.replace, ",", ";")
held(text.replace, ",", ";", 1)
held(text.replace, ",")
data = b"a,b c\nd\t"
held(data.split, b",")
held(data.split, maxsplit=1)
held(data.rsplit, None, 1)
held(data.splitlines, keepends=True)
held(data.expandtabs, 4)
held(data.replace, b",", b";")
held(data.split, ",")
split = text.split
parts = split(",")
print(parts, split(maxsplit=1))


class Index:
    def __init__(self, value: int) -> None:
        self.value = value

    def __index__(self) -> int:
        print("index")
        return self.value


class Truth:
    def __bool__(self) -> bool:
        print("bool")
        return False


# Python 3.11 converts the argument to an integer, and later releases test it.
for function in ["a\nb".splitlines, b"a\nb".splitlines]:
    for keep in [1, 0, -1, True, "yes", "", None, 1.5, 2**31, 2**70, [], Index(1), Index(0), Truth()]:
        held(function, keep)
        held(function, keepends=keep)
# The count of `str.replace` has a name since Python 3.13.
held(text.replace, ",", ";", count=1)
held(text.replace, ",", new=";")
held(data.replace, b",", b";", count=1)
