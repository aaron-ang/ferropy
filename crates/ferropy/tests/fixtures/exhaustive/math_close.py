import math

from show import show

# Values around the domains and the poles of the functions, with the zeros and
# infinities. The results of these functions may differ from CPython's in the
# last digits, so the test compares them with a tolerance.
FLOATS: list[float] = [
    0.0,
    -0.0,
    0.5,
    -0.5,
    1.0,
    -1.0,
    1.5,
    -1.5,
    2.0,
    -2.0,
    10.0,
    -30.0,
    700.0,
    -745.0,
    1e-300,
    5e-324,
    0.9999999999999999,
    -0.9999999999999999,
    1.0000000000000002,
    float("inf"),
    float("-inf"),
    float("nan"),
]


# CPython's `lgamma` at 1.5 and -1.5 is about 8 ulps from the correctly rounded
# value, which the native runtime gives. Beside the zeros of `lgamma`, at 1 and
# 2, CPython's own result is imprecise, so the comparison leaves those out.
def near_zero(x: float) -> bool:
    return abs(x - 1.0) < 1e-9 or abs(x - 2.0) < 1e-9


def unary(x: float) -> None:
    print("trig", x, show(lambda: math.sin(x)), show(lambda: math.cos(x)), show(lambda: math.tan(x)))
    print("inv", x, show(lambda: math.asin(x)), show(lambda: math.acos(x)), show(lambda: math.atan(x)))
    print("hyp", x, show(lambda: math.sinh(x)), show(lambda: math.cosh(x)), show(lambda: math.tanh(x)))
    print("ihyp", x, show(lambda: math.asinh(x)), show(lambda: math.acosh(x)), show(lambda: math.atanh(x)))
    print("exp", x, show(lambda: math.exp(x)), show(lambda: math.exp2(x)), show(lambda: math.expm1(x)))
    print("log", x, show(lambda: math.log(x)), show(lambda: math.log2(x)), show(lambda: math.log10(x)))
    print("log1p", x, show(lambda: math.log1p(x)), show(lambda: math.cbrt(x)), show(lambda: math.sqrt(x)))
    print("special", x, show(lambda: math.erf(x)), show(lambda: math.erfc(x)))
    print("gamma", x, show(lambda: math.gamma(x)), show(lambda: math.lgamma(x)) if abs(x) != 1.5 and not near_zero(x) else "")
    print("angles", x, show(lambda: math.degrees(x)), show(lambda: math.radians(x)))


def pairs(x: float, y: float) -> None:
    print("atan2", x, y, show(lambda: math.atan2(x, y)), show(lambda: math.hypot(x, y)))
    print("pow", x, y, show(lambda: math.pow(x, y)), show(lambda: math.log(x, y)))
    print("dist", x, y, show(lambda: math.dist([x, 1.0], [y, 2.0])))
    print("hypot", x, y, show(lambda: math.hypot(x, y, 2.0)))


def logs(x: float) -> None:
    # A base of 1 and a base of 0 are domain errors, as are negative bases.
    print("base", x, show(lambda: math.log(x, 1.0)), show(lambda: math.log(x, 0.0)), show(lambda: math.log(x, -2.0)))
    print("base", x, show(lambda: math.log(x, 2)), show(lambda: math.log(x, 10)))


def main() -> None:
    for x in FLOATS:
        unary(x)
        logs(x)
    for x in FLOATS[:14]:
        for y in FLOATS[:14]:
            pairs(x, y)


main()
