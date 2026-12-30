from collections.abc import Callable


def held(function: Callable[..., object], *args: object, **named: object) -> None:
    try:
        print(repr(function(*args, **named)))
    except (TypeError, ValueError, LookupError) as error:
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
