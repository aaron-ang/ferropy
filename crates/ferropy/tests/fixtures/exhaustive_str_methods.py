from collections.abc import Callable


# The `repr` of the result, which also tells its type, or the exception.
def show(operation: Callable[[], object]) -> str:
    try:
        return repr(operation())
    except TypeError:
        return "TypeError"
    except ValueError:
        return "ValueError"


# Every string of up to `length` characters of `alphabet`.
def strings(alphabet: str, length: int) -> list[str]:
    found = [""]
    longest = [""]
    for _ in range(length):
        longest = [text + character for text in longest for character in alphabet]
        found.extend(longest)
    return found


def cases(s: str) -> None:
    print(repr(s), repr([s.upper(), s.lower(), s.casefold(), s.capitalize(), s.title()]))
    print(repr(s), repr(s.swapcase()), s.islower(), s.isupper(), s.istitle(), s.isalpha())
    print(repr(s), s.isdecimal(), s.isdigit(), s.isnumeric(), s.isalnum(), s.isascii())
    print(repr(s), s.isspace(), s.isprintable(), s.isidentifier())


def search(s: str, t: str, i: int | None, j: int | None) -> None:
    print(
        (s, t, i, j),
        s.find(t, i, j),
        s.rfind(t, i, j),
        s.count(t, i, j),
        s.startswith(t, i, j),
        s.endswith(t, i, j),
        s.startswith((t, "b"), i, j),
        s.endswith((t, "b"), i, j),
        show(lambda: s.index(t, i, j)),
        show(lambda: s.rindex(t, i, j)),
    )


def divide(s: str, t: str) -> None:
    print((s, t), show(lambda: s.partition(t)), show(lambda: s.rpartition(t)))
    print((s, t), repr([s.strip(t), s.lstrip(t), s.rstrip(t)]))
    print((s, t), repr([s.removeprefix(t), s.removesuffix(t)]))


def split(s: str, t: str | None, limit: int) -> None:
    print((s, t, limit), show(lambda: s.split(t, limit)), show(lambda: s.rsplit(t, limit)))


def replace(s: str, old: str, new: str, count: int) -> None:
    print((s, old, new, count), repr(s.replace(old, new, count)))


def pad(s: str, width: int, fill: str) -> None:
    print((s, width, fill), show(lambda: s.center(width, fill)))
    print((s, width, fill), show(lambda: s.ljust(width, fill)), show(lambda: s.rjust(width, fill)))


def translate(s: str, old: str, new: str, deleted: str) -> None:
    print((s, old, new, deleted), show(lambda: s.translate(str.maketrans(old, new, deleted))))


# Characters whose case, class or number of characters changes in unusual ways,
# or that only some methods take for a space, a line break or a digit.
KINDS = "aZ1_' \t\n\r\x1c\x85\u2028\u00df\u01c6\u0149\u0130\u03a3\u0301\u00b2\u0663\u4e00\U0001f600"
for text in strings(KINDS, 2):
    cases(text)
for text in strings("aZ1' \u00df\u01c5\u03a3\u0301", 3):
    cases(text)

bounds: list[int | None] = [None, -4, -3, -2, -1, 0, 1, 2, 3, 4, 2**64, -(2**64)]
for text in strings("a\u00e9", 3):
    for part in strings("a\u00e9", 2):
        divide(text, part)
        for lower in bounds:
            for upper in bounds:
                search(text, part, lower, upper)
        for replacement in ["", "a", "b\u00e9"]:
            for count in range(-1, 5):
                replace(text, part, replacement, count)
        for other in strings("a\u00e9", 2):
            translate(text, part, other, "")
            translate(text, part, other, "a")

for text in strings("a \u3000\x1c", 4):
    print(repr(text), repr([text.strip(), text.lstrip(), text.rstrip()]))
    print(repr(text), text.split(), text.rsplit())
    for limit in range(-1, 4):
        split(text, None, limit)
        split(text, " ", limit)
for text in strings("a\u00e9", 4):
    for part in strings("a\u00e9", 2):
        for limit in range(-1, 4):
            split(text, part, limit)
for text in strings("a\n\r\x0b\x85\u2028", 3):
    print(repr(text), text.splitlines(), text.splitlines(True))

for text in strings("a\u00e9", 3):
    for width in range(-1, 7):
        print((text, width), repr([text.center(width), text.ljust(width), text.rjust(width)]))
        for fill in ["", "*", "\u00e9", "ab"]:
            pad(text, width, fill)
for text in strings("a+-0\u00e9", 3):
    for width in range(-1, 6):
        print((text, width), repr(text.zfill(width)))
for text in strings("a\u00e9\t\n\r", 3):
    print(repr(text), repr(text.expandtabs()))
    for width in range(-1, 5):
        print((text, width), repr(text.expandtabs(width)))

for separator in strings("a\u00e9", 2):
    print(repr(separator), repr(separator.join([])), repr(separator.join("a\u00e9b")))
    for first in strings("a\u00e9", 1):
        print((separator, first), repr(separator.join([first])))
        for second in strings("a\u00e9", 1):
            print((separator, first, second), repr(separator.join((first, second))))
