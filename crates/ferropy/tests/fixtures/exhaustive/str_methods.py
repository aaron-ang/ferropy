from show import show


# Every string of up to `length` characters of `alphabet`.
def strings(alphabet: str, length: int) -> list[str]:
    found = [""]
    longest = [""]
    for _ in range(length):
        longest = [text + character for text in longest for character in alphabet]
        found.extend(longest)
    return found


def cases(s: str) -> object:
    return s.upper(), s.lower(), s.casefold(), s.capitalize(), s.title(), s.swapcase()


def classes(s: str) -> object:
    return s.islower(), s.isupper(), s.istitle(), s.isalpha(), s.isalnum(), s.isascii()


def kinds(s: str) -> object:
    return s.isdecimal(), s.isdigit(), s.isnumeric(), s.isspace(), s.isprintable(), s.isidentifier()


def find(s: str, t: str, i: int | None, j: int | None) -> object:
    return s.find(t, i, j), s.rfind(t, i, j), s.count(t, i, j)


def index(s: str, t: str, i: int | None, j: int | None) -> object:
    return s.index(t, i, j)


def rindex(s: str, t: str, i: int | None, j: int | None) -> object:
    return s.rindex(t, i, j)


def affixes(s: str, t: str, i: int | None, j: int | None) -> object:
    return (
        s.startswith(t, i, j),
        s.endswith(t, i, j),
        s.startswith((t, "b"), i, j),
        s.endswith((t, "b"), i, j),
    )


def partition(s: str, t: str) -> object:
    return s.partition(t)


def rpartition(s: str, t: str) -> object:
    return s.rpartition(t)


def strip(s: str, t: str) -> object:
    return s.strip(t), s.lstrip(t), s.rstrip(t), s.removeprefix(t), s.removesuffix(t)


def strip_spaces(s: str) -> object:
    return s.strip(), s.lstrip(), s.rstrip(), s.split(), s.rsplit()


def split(s: str, t: str | None, limit: int) -> object:
    return s.split(t, limit)


def rsplit(s: str, t: str | None, limit: int) -> object:
    return s.rsplit(t, limit)


def split_lines(s: str) -> object:
    return s.splitlines(), s.splitlines(True)


def replace(s: str, old: str, new: str, count: int) -> object:
    return s.replace(old, new, count)


def pad(s: str, width: int) -> object:
    return s.center(width), s.ljust(width), s.rjust(width)


def center(s: str, width: int, fill: str) -> object:
    return s.center(width, fill)


def ljust(s: str, width: int, fill: str) -> object:
    return s.ljust(width, fill)


def rjust(s: str, width: int, fill: str) -> object:
    return s.rjust(width, fill)


def zfill(s: str, width: int) -> object:
    return s.zfill(width)


def expand_tabs(s: str) -> object:
    return s.expandtabs()


def expand_tabs_to(s: str, width: int) -> object:
    return s.expandtabs(width)


def translate(s: str, old: str, new: str, deleted: str) -> object:
    return s.translate(str.maketrans(old, new, deleted))


def join(s: str, parts: list[str]) -> object:
    return s.join(parts)


def join_pair(s: str, first: str, second: str) -> object:
    return s.join((first, second))


def join_characters(s: str, text: str) -> object:
    return s.join(text)


# Characters whose case, class or number of characters changes in unusual ways,
# or that only some methods take for a space, a line break or a digit.
KINDS = "aZ1_' \t\n\r\x1c\x85\u2028\u00df\u01c6\u0149\u0130\u03a3\u0301\u00b2\u0663\u4e00\U0001f600"
for text in strings(KINDS, 2):
    print(repr(text), show(cases, text), show(classes, text), show(kinds, text))
for text in strings("aZ1' \u00df\u01c5\u03a3\u0301", 3):
    print(repr(text), show(cases, text), show(classes, text), show(kinds, text))

bounds: list[int | None] = [None, -4, -3, -2, -1, 0, 1, 2, 3, 4, 2**64, -(2**64)]
for text in strings("a\u00e9", 3):
    for part in strings("a\u00e9", 2):
        print((text, part), show(partition, text, part), show(rpartition, text, part))
        print((text, part), show(strip, text, part))
        for lower in bounds:
            for upper in bounds:
                print((text, part, lower, upper), show(find, text, part, lower, upper))
                print((text, part, lower, upper), show(index, text, part, lower, upper))
                print((text, part, lower, upper), show(rindex, text, part, lower, upper))
                print((text, part, lower, upper), show(affixes, text, part, lower, upper))
        for replacement in ["", "a", "b\u00e9"]:
            for count in range(-1, 5):
                shown = show(replace, text, part, replacement, count)
                print((text, part, replacement, count), shown)
        for other in strings("a\u00e9", 2):
            for deleted in ["", "a"]:
                shown = show(translate, text, part, other, deleted)
                print((text, part, other, deleted), shown)

for text in strings("a \u3000\x1c", 4):
    print(repr(text), show(strip_spaces, text))
    for limit in range(-1, 4):
        for separator in [None, " "]:
            print((text, separator, limit), show(split, text, separator, limit))
            print((text, separator, limit), show(rsplit, text, separator, limit))
for text in strings("a\u00e9", 4):
    for part in strings("a\u00e9", 2):
        for limit in range(-1, 4):
            print((text, part, limit), show(split, text, part, limit), show(rsplit, text, part, limit))
for text in strings("a\n\r\x0b\x85\u2028", 3):
    print(repr(text), show(split_lines, text))

for text in strings("a\u00e9", 3):
    for width in range(-1, 7):
        print((text, width), show(pad, text, width))
        for fill in ["", "*", "\u00e9", "ab"]:
            print((text, width, fill), show(center, text, width, fill))
            print((text, width, fill), show(ljust, text, width, fill), show(rjust, text, width, fill))
for text in strings("a+-0\u00e9", 3):
    for width in range(-1, 6):
        print((text, width), show(zfill, text, width))
for text in strings("a\u00e9\t\n\r", 3):
    print(repr(text), show(expand_tabs, text))
    for width in range(-1, 5):
        print((text, width), show(expand_tabs_to, text, width))

for joint in strings("a\u00e9", 2):
    print(repr(joint), show(join, joint, []), show(join_characters, joint, "a\u00e9b"))
    for first in strings("a\u00e9", 1):
        print((joint, first), show(join, joint, [first]))
        for second in strings("a\u00e9", 1):
            print((joint, first, second), show(join_pair, joint, first, second))
