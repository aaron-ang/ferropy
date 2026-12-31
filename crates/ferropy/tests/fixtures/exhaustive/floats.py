from collections.abc import Callable

from show import show


def unary(x: float) -> object:
    return -x, +x, abs(x), not x, bool(x), str(x), x == x, x != x, hash(x) == hash(x + 0.0)


def formats(x: float) -> object:
    return f"{x} {x!r} {x:.3f} {x:e} {x:g} {x:,.1f}"


def truth(x: float) -> object:
    return "true" if x else "false"


def truncate(x: float) -> object:
    return int(x)


def round_to_int(x: float) -> object:
    return round(x)


def arithmetic(x: float, y: float) -> object:
    return x + y, x - y, x * y


def compare(x: float, y: float) -> object:
    return x == y, x != y, x < y, x <= y, x > y, x >= y, min(x, y), max(x, y)


def conditions(x: float, y: float) -> object:
    found = ""
    if x == y:
        found += "=="
    if x != y:
        found += "!="
    if x < y:
        found += "<"
    if x <= y:
        found += "<="
    if x > y:
        found += ">"
    if x >= y:
        found += ">="
    return found


def divide(x: float, y: float) -> object:
    return x / y


def floor_div(x: float, y: float) -> object:
    return x // y


def modulo(x: float, y: float) -> object:
    return x % y


def in_place(x: float, y: float) -> object:
    total = x
    total += y
    difference = x
    difference -= y
    product = x
    product *= y
    return total, difference, product


def in_place_divide(x: float, y: float) -> object:
    x /= y
    return x


def in_place_floor_div(x: float, y: float) -> object:
    x //= y
    return x


def in_place_modulo(x: float, y: float) -> object:
    x %= y
    return x


def parse(text: str) -> object:
    return float(text)


single: list[Callable[[float], object]] = [unary, formats, truth, truncate, round_to_int]
pairs: list[Callable[[float, float], object]] = [
    arithmetic,
    compare,
    conditions,
    divide,
    floor_div,
    modulo,
    in_place,
    in_place_divide,
    in_place_floor_div,
    in_place_modulo,
]

values: list[float] = [0.0, 0.1, 0.5, 1.0, 1.5, 2.0, 2.5, 3.0, 7.0, 1e16, 2.0**53, 1e22, 1e300, 5e-324]
values.extend([2.2250738585072014e-308, 1.7976931348623157e308, float("inf"), float("nan")])
values.extend([-value for value in values])
# A `float` parameter also takes an `int`, which keeps its type.
values.extend([0, 3, -7, 2**53 + 1, -(2**63), 2**64])
for a in values:
    print(a, [show(operation, a) for operation in single])
    for b in values:
        print(a, b, [show(operation, a, b) for operation in pairs])

# Every text of up to five of these characters.
texts: list[str] = [""]
longest: list[str] = [""]
for _ in range(5):
    longest = [text + character for text in longest for character in "09.e-_ "]
    texts.extend(longest)
for word in ["inf", "Infinity", "NAN", "nan", "iNf", "infinit", "in", "na", "nan0", "nan(1)"]:
    texts.extend([word, "+" + word, "-" + word, " " + word + "\n", "- " + word, word + "_"])
for number in ["1", "1.5", "\u0663", "\u0663.\u0665", "1\u0663e\u0662", "\u00b2", "\uff11"]:
    for space in ["", " ", "\t", "\x1c", "\x85", "\u3000", "\u200b", "\x00"]:
        texts.extend([number + space, space + number, space + number + space])
texts.extend(["1E5", "1e+5", "1e5.0", "0x1p3", "0b1", "1j", "1,5", "--1", "+-1", "1__0", "1_e5"])
texts.extend(["1e308", "1e309", "-1e309", "1e-400", "-1e-400", "1e99999999999999999999"])
texts.extend(["1e-99999999999999999999", "0e99999999999999999999", "0" * 400 + "1", "9" * 400])
# Texts between two floats, which round to the nearest, or to the even one.
texts.extend(["9007199254740993", "9007199254740993.0000000000000000000000000001"])
texts.extend(["2.4703282292062327e-324", "2.4703282292062328e-324", "2.2250738585072011e-308"])
texts.extend(["1.7976931348623158e308", "1.7976931348623159e308"])
for text in texts:
    print(repr(text), show(parse, text))
