from collections.abc import Callable

from show import show


# Every `bytes` of up to `length` of the bytes in `alphabet`.
def sequences(alphabet: bytes, length: int) -> list[bytes]:
    found = [b""]
    longest = [b""]
    for _ in range(length):
        longest = [data + bytes([value]) for data in longest for value in alphabet]
        found.extend(longest)
    return found


def cases(b: bytes) -> object:
    return b.upper(), b.lower(), b.swapcase(), b.capitalize(), b.title()


def classes(b: bytes) -> object:
    return b.islower(), b.isupper(), b.istitle(), b.isalpha(), b.isdigit(), b.isalnum()


def kinds(b: bytes) -> object:
    return b.isspace(), b.isascii()


def find(b: bytes, part: bytes, i: int | None, j: int | None) -> object:
    return b.find(part, i, j), b.rfind(part, i, j), b.count(part, i, j)


def index(b: bytes, part: bytes, i: int | None, j: int | None) -> object:
    return b.index(part, i, j)


def rindex(b: bytes, part: bytes, i: int | None, j: int | None) -> object:
    return b.rindex(part, i, j)


def affixes(b: bytes, part: bytes, i: int | None, j: int | None) -> object:
    return (
        b.startswith(part, i, j),
        b.endswith(part, i, j),
        b.startswith((part, b"b"), i, j),
        b.endswith((part, b"b"), i, j),
    )


def find_value(b: bytes, value: int, i: int | None) -> object:
    return b.find(value, i)


def rfind_value(b: bytes, value: int, i: int | None) -> object:
    return b.rfind(value, i)


def count_value(b: bytes, value: int, i: int | None) -> object:
    return b.count(value, i)


def index_value(b: bytes, value: int, i: int | None) -> object:
    return b.index(value, i)


def rindex_value(b: bytes, value: int, i: int | None) -> object:
    return b.rindex(value, i)


def partition(b: bytes, separator: bytes) -> object:
    return b.partition(separator)


def rpartition(b: bytes, separator: bytes) -> object:
    return b.rpartition(separator)


def strip(b: bytes, part: bytes) -> object:
    return b.strip(part), b.lstrip(part), b.rstrip(part), b.removeprefix(part), b.removesuffix(part)


def strip_spaces(b: bytes) -> object:
    return b.strip(), b.lstrip(), b.rstrip(), b.split(), b.rsplit()


def split(b: bytes, separator: bytes | None, limit: int) -> object:
    return b.split(separator, limit)


def rsplit(b: bytes, separator: bytes | None, limit: int) -> object:
    return b.rsplit(separator, limit)


def split_lines(b: bytes) -> object:
    return b.splitlines(), b.splitlines(True)


def replace(b: bytes, old: bytes, new: bytes, count: int) -> object:
    return b.replace(old, new, count)


def pad(b: bytes, width: int) -> object:
    return b.center(width), b.ljust(width), b.rjust(width)


def center(b: bytes, width: int, fill: bytes) -> object:
    return b.center(width, fill)


def ljust(b: bytes, width: int, fill: bytes) -> object:
    return b.ljust(width, fill)


def rjust(b: bytes, width: int, fill: bytes) -> object:
    return b.rjust(width, fill)


def zfill(b: bytes, width: int) -> object:
    return b.zfill(width)


def expand_tabs(b: bytes) -> object:
    return b.expandtabs()


def expand_tabs_to(b: bytes, width: int) -> object:
    return b.expandtabs(width)


def translate(b: bytes, old: bytes, new: bytes, deleted: bytes) -> object:
    return b.translate(bytes.maketrans(old, new), deleted), b.translate(None, deleted)


def translate_with(b: bytes, table: bytes) -> object:
    return b.translate(table)


def join(b: bytes, parts: list[bytes]) -> object:
    return b.join(parts)


def join_pair(b: bytes, first: bytes, second: bytes) -> object:
    return b.join((first, second))


def to_hex(b: bytes) -> object:
    return b.hex()


def to_hex_groups(b: bytes, separator: str, size: int) -> object:
    return b.hex(separator, size)


def from_hex(text: str) -> object:
    return bytes.fromhex(text)


def utf8(b: bytes) -> object:
    return b.decode()


def utf8_ignore(b: bytes) -> object:
    return b.decode("utf-8", "ignore")


def utf8_replace(b: bytes) -> object:
    return b.decode("utf-8", "replace")


def utf8_backslashes(b: bytes) -> object:
    return b.decode("utf-8", "backslashreplace")


def ascii_strict(b: bytes) -> object:
    return b.decode("ascii")


def ascii_ignore(b: bytes) -> object:
    return b.decode("ascii", "ignore")


def ascii_replace(b: bytes) -> object:
    return b.decode("ascii", "replace")


def ascii_backslashes(b: bytes) -> object:
    return b.decode("ascii", "backslashreplace")


def latin1(b: bytes) -> object:
    return b.decode("latin-1")


decoders: list[Callable[[bytes], object]] = [
    utf8,
    utf8_ignore,
    utf8_replace,
    utf8_backslashes,
    ascii_strict,
    ascii_ignore,
    ascii_replace,
    ascii_backslashes,
    latin1,
]

every = bytes(range(256))
for data in [every, *[bytes([value]) for value in every], *sequences(b"aZ1' \t\n\xe9\x00", 3)]:
    print(data, show(cases, data), show(classes, data), show(kinds, data))
    print(data, show(to_hex, data), show(strip_spaces, data))

bounds: list[int | None] = [None, -4, -3, -2, -1, 0, 1, 2, 3, 4, 2**64, -(2**64)]
for data in sequences(b"a\xe9", 3):
    for part in sequences(b"a\xe9", 2):
        print((data, part), show(partition, data, part), show(rpartition, data, part))
        print((data, part), show(strip, data, part))
        for lower in bounds:
            for upper in bounds:
                print((data, part, lower, upper), show(find, data, part, lower, upper))
                print((data, part, lower, upper), show(index, data, part, lower, upper))
                print((data, part, lower, upper), show(rindex, data, part, lower, upper))
                print((data, part, lower, upper), show(affixes, data, part, lower, upper))
        for replacement in [b"", b"a", b"b\xe9"]:
            for count in range(-1, 5):
                shown = show(replace, data, part, replacement, count)
                print((data, part, replacement, count), shown)
        for other in sequences(b"a\xe9", 2):
            for deleted in [b"", b"a"]:
                shown = show(translate, data, part, other, deleted)
                print((data, part, other, deleted), shown)
    for value in [-(2**64), -1, 0, 97, 233, 255, 256, 2**64]:
        for lower in bounds:
            print((data, value, lower), show(find_value, data, value, lower))
            print((data, value, lower), show(rfind_value, data, value, lower))
            print((data, value, lower), show(count_value, data, value, lower))
            print((data, value, lower), show(index_value, data, value, lower))
            print((data, value, lower), show(rindex_value, data, value, lower))
    for table in [b"", every[:255], every, every[::-1], every + b"a"]:
        print((data, len(table)), show(translate_with, data, table))

for data in sequences(b"a \t\x0b\x1c", 4):
    print(data, show(strip_spaces, data))
    for limit in range(-1, 4):
        for separator in [None, b" "]:
            print((data, separator, limit), show(split, data, separator, limit))
            print((data, separator, limit), show(rsplit, data, separator, limit))
for data in sequences(b"a\xe9", 4):
    for part in sequences(b"a\xe9", 2):
        for limit in range(-1, 4):
            print((data, part, limit), show(split, data, part, limit), show(rsplit, data, part, limit))
for data in sequences(b"a\n\r\x0b\x85", 3):
    print(data, show(split_lines, data))

for data in sequences(b"a\xe9", 3):
    for width in range(-1, 7):
        print((data, width), show(pad, data, width))
        for fill in [b"", b"*", b"\xe9", b"ab"]:
            print((data, width, fill), show(center, data, width, fill))
            print((data, width, fill), show(ljust, data, width, fill), show(rjust, data, width, fill))
for data in sequences(b"a+-0\xe9", 3):
    for width in range(-1, 6):
        print((data, width), show(zfill, data, width))
for data in sequences(b"a\xe9\t\n\r", 3):
    print(data, show(expand_tabs, data))
    for width in range(-1, 5):
        print((data, width), show(expand_tabs_to, data, width))

for joint in sequences(b"a\xe9", 2):
    print(joint, show(join, joint, []))
    for first in sequences(b"a\xe9", 1):
        print((joint, first), show(join, joint, [first]))
        for second in sequences(b"a\xe9", 1):
            print((joint, first, second), show(join_pair, joint, first, second))

for length in range(9):
    for grouping in ["", ":", "\x00", "\x7f", "\x80", "\u20ac", "ab"]:
        for size in range(-9, 10):
            shown = show(to_hex_groups, every[-length:], grouping, size)
            print((length, grouping, size), shown)
hexadecimal = ["", "0", "9", "a", "F", "g", " ", "\n", "\x1c", "\u0663", "\x00"]
for first in hexadecimal:
    for second in hexadecimal:
        for third in hexadecimal:
            for fourth in hexadecimal:
                text = first + second + third + fourth
                print(repr(text), show(from_hex, text))

# The first and last bytes of each range that UTF-8 treats alike.
for data in sequences(b"a\x7f\x80\x8f\x90\x9f\xa0\xbf\xc1\xc2\xe0\xe1\xed\xf0\xf1\xf4\xf5", 3):
    print(data, [show(decode, data) for decode in decoders])
for start in b"\xf0\xf1\xf4":
    for tail in sequences(b"a\x80\x8f\x90\xbf\xf0", 4):
        data = bytes([start]) + tail
        # Newer versions of Unicode assign characters in this range, which
        # changes how `repr` shows them.
        if b"\xf0\xbf" not in data:
            print(data, show(utf8, data), show(utf8_ignore, data), show(utf8_replace, data))
