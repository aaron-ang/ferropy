from collections.abc import Callable

from show import show


def unary(n: int) -> object:
    return (
        -n,
        +n,
        ~n,
        abs(n),
        not n,
        bool(n),
        int(n),
        str(n),
        bin(n),
        oct(n),
        hex(n),
        ascii(n),
        hash(n) == hash(n + 0),
        round(n),
    )


def formats(n: int) -> object:
    return f"{n} {n!r} {n:x} {n:#o} {n:b} {n:,}"


def to_float(n: int) -> object:
    return float(n)


def through_float(n: int) -> object:
    return int(float(n))


def to_complex(n: int) -> object:
    return complex(n)


def powers(n: int) -> object:
    return n**0, n**1, n**2, n**3, n**5, n**12


def reciprocal(n: int) -> object:
    return n**-1


def reciprocal_square(n: int) -> object:
    return n**-2


def truth(n: int) -> object:
    return "true" if n else "false"


def round_to(n: int, digits: int) -> object:
    return round(n, digits)


def arithmetic(n: int, m: int) -> object:
    return n + m, n - m, n * m, n & m, n | m, n ^ m


def compare(n: int, m: int) -> object:
    return n == m, n != m, n < m, n <= m, n > m, n >= m, min(n, m), max(n, m)


def conditions(n: int, m: int) -> object:
    found = ""
    if n == m:
        found += "=="
    if n != m:
        found += "!="
    if n < m:
        found += "<"
    if n <= m:
        found += "<="
    if n > m:
        found += ">"
    if n >= m:
        found += ">="
    return found


def floor_div(n: int, m: int) -> object:
    return n // m


def modulo(n: int, m: int) -> object:
    return n % m


def divmod_ints(n: int, m: int) -> object:
    return divmod(n, m)


def pow_mod(a: int, b: int, m: int) -> object:
    return pow(a, b, m)


def divide(n: int, m: int) -> object:
    return n / m


def left_shift(n: int, m: int) -> object:
    return n << m


def right_shift(n: int, m: int) -> object:
    return n >> m


def in_place(n: int, m: int) -> object:
    total = n
    total += m
    difference = n
    difference -= m
    product = n
    product *= m
    both = n
    both &= m
    either = n
    either |= m
    one = n
    one ^= m
    return total, difference, product, both, either, one


def in_place_floor_div(n: int, m: int) -> object:
    n //= m
    return n


def in_place_modulo(n: int, m: int) -> object:
    n %= m
    return n


def in_place_left_shift(n: int, m: int) -> object:
    n <<= m
    return n


def in_place_right_shift(n: int, m: int) -> object:
    n >>= m
    return n


def in_place_items(n: int, m: int) -> object:
    results = [n] * 6
    results[0] += m
    results[1] -= m
    results[2] *= m
    results[3] &= m
    results[4] |= m
    results[5] ^= m
    return results


# Operands that the function itself computed, up to the ends of the range of a
# machine integer and past them.
def computed(n: int, m: int, count: int, offset: int) -> object:
    a = (n << count) + offset
    b = (m << count) - offset
    return a, b, -a, ~a, a + b, a - b, a * b, a & b, a | b, a ^ b, a < b, a == b, a >> 1, a << 1


def computed_floor_div(n: int, m: int, count: int, offset: int) -> object:
    return ((n << count) + offset) // (m + offset)


def computed_modulo(n: int, m: int, count: int, offset: int) -> object:
    return ((n << count) + offset) % (m + offset)


def computed_divide(n: int, m: int, count: int, offset: int) -> object:
    return ((n << count) + offset) / (m + offset)


def compare_float(n: int, x: float) -> object:
    return n == x, n != x, n < x, n <= x, n > x, n >= x, x == n, x != n, x < n, x <= n, x > n, x >= n


def float_conditions(n: int, x: float) -> object:
    found = ""
    if n == x:
        found += "=="
    if n != x:
        found += "!="
    if n < x:
        found += "<"
    if n <= x:
        found += "<="
    if n > x:
        found += ">"
    if n >= x:
        found += ">="
    return found


def add_float(n: int, x: float) -> object:
    return n + x


def add_to_float(n: int, x: float) -> object:
    return x + n


def subtract_float(n: int, x: float) -> object:
    return n - x


def subtract_from_float(n: int, x: float) -> object:
    return x - n


def multiply_float(n: int, x: float) -> object:
    return n * x


def multiply_float_by(n: int, x: float) -> object:
    return x * n


def divide_by_float(n: int, x: float) -> object:
    return n / x


def divide_float(n: int, x: float) -> object:
    return x / n


def floor_div_by_float(n: int, x: float) -> object:
    return n // x


def floor_div_float(n: int, x: float) -> object:
    return x // n


def modulo_by_float(n: int, x: float) -> object:
    return n % x


def modulo_float(n: int, x: float) -> object:
    return x % n


def booleans(p: bool, q: bool) -> object:
    return p & q, p | q, p ^ q, p + q, p - q, p * q, p << q, p >> q, p < q, p == q


def boolean(p: bool) -> object:
    return -p, +p, abs(p), int(p), float(p), not p


def mixed(p: bool, n: int) -> object:
    return p + n, n - p, p * n, p & n, n | p, p ^ n, p < n, n == p


def parse(text: str) -> object:
    return int(text)


def parse_base(text: str, base: int) -> object:
    return int(text, base)


def truncate(x: float) -> object:
    return int(x)


def round_float(x: float) -> object:
    return round(x)


single: list[Callable[[int], object]] = [
    unary,
    formats,
    to_float,
    through_float,
    to_complex,
    powers,
    reciprocal,
    reciprocal_square,
    truth,
]
pairs: list[Callable[[int, int], object]] = [
    arithmetic,
    compare,
    conditions,
    floor_div,
    modulo,
    divmod_ints,
    divide,
    right_shift,
    in_place,
    in_place_floor_div,
    in_place_modulo,
    in_place_right_shift,
    in_place_items,
]
with_float: list[Callable[[int, float], object]] = [
    compare_float,
    float_conditions,
    add_float,
    add_to_float,
    subtract_float,
    subtract_from_float,
    multiply_float,
    multiply_float_by,
    divide_by_float,
    divide_float,
    floor_div_by_float,
    floor_div_float,
    modulo_by_float,
    modulo_float,
]
from_computed: list[Callable[[int, int, int, int], object]] = [
    computed,
    computed_floor_div,
    computed_modulo,
    computed_divide,
]

values = [0, 1, -1, 2, -2, 3, -3, 7, -7, 10, -10, 63, 64]
for bits in [8, 30, 31, 32, 53, 60, 62, 63, 64, 65, 127, 128]:
    size = 1 << bits
    for offset in [-1, 0, 1]:
        values.append(size + offset)
        values.append(-size + offset)

counts = [-(2**64), -1, 0, 1, 2, 31, 32, 33, 62, 63, 64, 65, 128, 2**62, 2**63 - 1, 2**64, 2**70]
floats = [0.0, -0.0, 0.5, -1.5, 2.0**31, 2.0**53, 2.0**63, -(2.0**63), 2.0**64, 1e30]
floats.extend([float("inf"), float("-inf"), float("nan")])

for a in values:
    print(a, [show(operation, a) for operation in single])
    for b in values:
        print(a, b, [show(operation, a, b) for operation in pairs])
        print(a, b, [show(operation, a, b) for operation in with_float])
    for count in counts:
        print(a, count, show(left_shift, a, count), show(in_place_left_shift, a, count))
    for digits in range(-21, 3):
        print(a, digits, show(round_to, a, digits))
    for x in floats:
        print(a, x, [show(operation, a, x) for operation in with_float])
    for p in [False, True]:
        print(p, a, show(mixed, p, a), show(floor_div, a, p), show(modulo, a, p))

# Around the largest float, where a conversion to one overflows.
for exponent in [1023, 1024, 1025]:
    for offset in [-(1 << 970) - 1, -(1 << 970), -1, 0, 1]:
        large = (1 << exponent) + offset
        print(exponent, offset, show(to_float, large), show(to_float, -large))
        for b in [0, 1, -3, 1 << 1000]:
            print(exponent, offset, b, show(divide, large, b), show(divide, b, large))
        for x in floats:
            print(exponent, offset, x, [show(operation, large, x) for operation in with_float])

for a in range(-3, 4):
    for b in range(-3, 4):
        for count in [0, 1, 29, 30, 31, 52, 53, 59, 60, 61, 62, 63, 64]:
            for offset in [-1, 0, 1]:
                shown = [show(operation, a, b, count, offset) for operation in from_computed]
                print(a, b, count, offset, shown)

for p in [False, True]:
    print(p, show(boolean, p))
    for q in [False, True]:
        print(p, q, show(booleans, p, q), show(floor_div, p, q), show(modulo, p, q))

for a in [-3, -1, 0, 1, 2, 3, 7]:
    for b in [-3, -1, 0, 1, 2, 5]:
        for m in [-7, -5, -1, 0, 1, 4, 5, 7]:
            print(a, b, m, show(pow_mod, a, b, m))

for number in [0.0, -0.0, 0.5, -0.5, 1.5, 2.5, -2.5, 1e15 + 0.5, 1e30, *floats]:
    print(number, show(truncate, number), show(round_float, number))
    for sign in [-1.0, 1.0]:
        for scale in [2.0**31, 2.0**32, 2.0**53, 2.0**63, 2.0**64]:
            x = sign * scale + number
            print(number, sign, scale, show(truncate, x), show(round_float, x))

alphabet = ["", "0", "1", "9", "a", "_", "-", " ", "x", "\u0663"]
for first in alphabet:
    for second in alphabet:
        for third in alphabet:
            text = first + second + third
            print(repr(text), show(parse, text))
            for base in [-1, 0, 1, 2, 10, 16, 36, 37]:
                print(repr(text), base, show(parse_base, text, base))
