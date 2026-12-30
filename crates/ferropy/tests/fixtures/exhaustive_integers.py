from collections.abc import Callable


# The `repr` of the result, which also tells its type, or the exception.
def show(operation: Callable[[], object]) -> str:
    try:
        return repr(operation())
    except ZeroDivisionError:
        return "ZeroDivisionError"
    except OverflowError:
        return "OverflowError"
    except MemoryError:
        return "MemoryError"
    except ValueError:
        return "ValueError"


def unary(n: int) -> None:
    print(n, -n, +n, ~n, abs(n), not n, bool(n), int(n), str(n), hash(n) == hash(n + 0))
    print(n, show(lambda: float(n)), show(lambda: int(float(n))), show(lambda: complex(n)))
    print(n, n**0, n**1, n**2, n**3, show(lambda: n**-1), show(lambda: n**-2))
    print(n, round(n), f"{n:x} {n:#o} {n:b} {n:,}")


def arithmetic(n: int, m: int) -> None:
    print(n, m, n + m, n - m, n * m, n & m, n | m, n ^ m)
    print(n, m, n == m, n != m, n < m, n <= m, n > m, n >= m, min(n, m), max(n, m))
    print(n, m, show(lambda: n // m), show(lambda: n % m), show(lambda: n / m))
    print(n, m, show(lambda: n >> m))


def shift(n: int, count: int) -> None:
    print(n, count, show(lambda: n << count))


def in_place(n: int, m: int) -> None:
    results = [n] * 6
    results[0] += m
    results[1] -= m
    results[2] *= m
    results[3] &= m
    results[4] |= m
    results[5] ^= m
    print(n, m, results)


def with_float(n: int, x: float) -> None:
    print(n, x, n == x, n != x, n < x, n <= x, n > x, n >= x, x < n, x <= n, x > n, x >= n)
    print(n, x, show(lambda: n + x), show(lambda: n - x), show(lambda: n * x))
    print(n, x, show(lambda: n / x), show(lambda: n // x), show(lambda: n % x))


def booleans(p: bool, q: bool) -> None:
    print(p, q, p & q, p | q, p ^ q, p + q, p - q, p * q, p << q, p >> q, p < q, p == q)
    print(p, q, -p, +p, abs(p), int(p), float(p), show(lambda: p // q), show(lambda: p % q))


def mixed(p: bool, n: int) -> None:
    print(p, n, p + n, n - p, p * n, p & n, n | p, p ^ n, p < n, n == p, show(lambda: n // p))


def parse(text: str, base: int) -> None:
    print(repr(text), base, show(lambda: int(text)), show(lambda: int(text, base)))


values = [0, 1, -1, 2, -2, 3, -3, 7, -7, 10, -10, 63, 64]
for bits in [8, 31, 32, 53, 62, 63, 64, 65, 127, 128]:
    power = 1 << bits
    for offset in [-1, 0, 1]:
        values.append(power + offset)
        values.append(-power + offset)

for a in values:
    unary(a)
    for b in values:
        arithmetic(a, b)
        in_place(a, b)
        with_float(a, b)
    for count in [-(2**64), -1, 0, 1, 2, 31, 32, 33, 62, 63, 64, 65, 128, 2**62, 2**63 - 1, 2**64, 2**70]:
        shift(a, count)
    for digits in range(-21, 3):
        print(a, digits, round(a, digits))
    for x in [0.0, -0.0, 0.5, -1.5, 2.0**31, 2.0**53, 2.0**63, -(2.0**63), 2.0**64, 1e30]:
        with_float(a, x)
    mixed(False, a)
    mixed(True, a)

booleans(False, False)
booleans(False, True)
booleans(True, False)
booleans(True, True)

for number in [0.0, -0.0, 0.5, -0.5, 1.5, 2.5, -2.5, 1e15 + 0.5, 1e30]:
    print(number, int(number), round(number), bool(number))
    for sign in [-1.0, 1.0]:
        for size in [2.0**31, 2.0**32, 2.0**53, 2.0**63, 2.0**64]:
            print(number, sign, size, int(sign * size + number))

alphabet = ["", "0", "1", "9", "a", "_", "-", " ", "x", "\u0663"]
for first in alphabet:
    for second in alphabet:
        for third in alphabet:
            for base in [-1, 0, 1, 2, 10, 16, 36, 37]:
                parse(first + second + third, base)
