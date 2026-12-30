import math

from show import show

# Values at the edges of the domains, the zeros and the infinities.
FLOATS: list[float] = [
    0.0,
    -0.0,
    0.5,
    -0.5,
    1.0,
    -1.0,
    1.5,
    2.0,
    -2.5,
    7.0,
    2.0**53,
    2.0**53 + 2.0,
    2.0**63,
    1e308,
    -1e308,
    1.7976931348623157e308,
    2.2250738585072014e-308,
    5e-324,
    -5e-324,
    float("inf"),
    float("-inf"),
    float("nan"),
]

# Integers beyond the range of a machine word and of a float, and `bool`.
INTS: list[int] = [
    0,
    1,
    -1,
    2,
    5,
    -7,
    2**53,
    2**53 + 1,
    2**63,
    2**63 - 1,
    -(2**63),
    10**400,
    -(10**400),
    True,
    False,
]


class Plain:
    def __init__(self, value: float) -> None:
        self.value: float = value

    def __float__(self) -> float:
        return self.value


class Indexed:
    def __init__(self, value: int) -> None:
        self.value: int = value

    def __index__(self) -> int:
        return self.value


class Both:
    def __float__(self) -> float:
        return 4.0

    def __index__(self) -> int:
        return 9


class Raising:
    def __float__(self) -> float:
        raise ValueError("float")


def unary(x: float) -> None:
    print("x", x, show(lambda: math.sqrt(x)), show(lambda: math.fabs(x)))
    print("x", x, show(lambda: math.isfinite(x)), show(lambda: math.isinf(x)), show(lambda: math.isnan(x)))
    print("x", x, show(lambda: math.frexp(x)), show(lambda: math.modf(x)))
    print("x", x, show(lambda: math.floor(x)), show(lambda: math.ceil(x)), show(lambda: math.trunc(x)))
    print("x", x, show(lambda: math.ulp(x)), show(lambda: math.copysign(x, -1.0)))
    print("x", x, show(lambda: math.ldexp(x, 3)), show(lambda: math.ldexp(x, -1080)))
    print("x", x, show(lambda: math.fmod(x, 3.0)), show(lambda: math.remainder(x, 3.0)))
    print("x", x, show(lambda: math.fmod(x, 0.0)), show(lambda: math.remainder(x, 0.0)))
    print("x", x, show(lambda: math.nextafter(x, math.inf)), show(lambda: math.nextafter(x, -math.inf)))


def pairs(x: float, y: float) -> None:
    print("pair", x, y, show(lambda: math.copysign(x, y)), show(lambda: math.fmod(x, y)))
    print("pair", x, y, show(lambda: math.remainder(x, y)), show(lambda: math.nextafter(x, y)))
    print("pair", x, y, show(lambda: math.isclose(x, y)), show(lambda: math.isclose(x, y, rel_tol=0.1)))
    print("pair", x, y, show(lambda: math.isclose(x, y, abs_tol=0.5)), show(lambda: math.isclose(x, y, rel_tol=0.0)))
    print("pair", x, y, show(lambda: math.fsum([x, y])), show(lambda: math.dist([x], [y])))


def integers(n: int) -> None:
    print("int", n, show(lambda: math.isqrt(n)))
    print("int", n, show(lambda: math.gcd(n, 12)), show(lambda: math.lcm(n, 4)))
    print("int", n, show(lambda: math.comb(n, 2)), show(lambda: math.perm(n, 2)))
    print("int", n, show(lambda: math.comb(5, n)))
    print("int", n, show(lambda: math.sqrt(n)), show(lambda: math.floor(n)), show(lambda: math.ldexp(1.0, n)))


# Factorials of large numbers take too long to compute, so only small ones run.
def small(n: int) -> None:
    print("small", n, show(lambda: math.factorial(n)), show(lambda: math.perm(n)))


def integer_pairs(n: int, m: int) -> None:
    print("pair", n, m, show(lambda: math.gcd(n, m)), show(lambda: math.lcm(n, m)))
    print("pair", n, m, show(lambda: math.gcd(n, m, 6)))


# Counting combinations and permutations takes time in the second argument.
def counted(n: int, m: int) -> None:
    print("counted", n, m, show(lambda: math.comb(n, m)), show(lambda: math.perm(n, m)))


def objects() -> None:
    print("objects", show(lambda: math.sqrt(Plain(4.0))), show(lambda: math.sqrt(Indexed(9))))
    print("objects", show(lambda: math.sqrt(Both())), show(lambda: math.gcd(Indexed(6), 4)))
    print("objects", show(lambda: math.floor(Plain(2.5))), show(lambda: math.isclose(Raising(), 1.0)))
    print("objects", show(lambda: math.comb(Indexed(5), 2)), show(lambda: math.factorial(Indexed(4))))


def sums() -> None:
    print("sums", show(lambda: math.fsum([0.1] * 10)), show(lambda: math.fsum([1e100, 1.0, -1e100])))
    print("sums", show(lambda: math.fsum([])), show(lambda: math.fsum([math.inf, -math.inf])))
    print("sums", show(lambda: math.prod([1.5, 2, True])), show(lambda: math.prod([1], start=3)))
    print("sums", show(lambda: math.prod(range(1, 6))), show(lambda: math.prod(["a"], start="")))


def constants() -> None:
    print("constants", math.pi, math.e, math.tau, math.inf, math.nan)
    print("constants", -math.inf, math.nan == math.nan, math.nan in [math.nan])


def main() -> None:
    for x in FLOATS:
        unary(x)
    for x in FLOATS[:12]:
        for y in FLOATS[:12]:
            pairs(x, y)
    for n in INTS:
        integers(n)
    for n in [0, 1, -1, 2, 5, -7, True, False, 20]:
        small(n)
    for n in INTS[:8]:
        for m in INTS[:8]:
            integer_pairs(n, m)
        for m in [0, 1, 2, 5, -1, -7, True, False]:
            counted(n, m)
    objects()
    sums()
    constants()


main()
