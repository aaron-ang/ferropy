"""Functions of `math` where programs hold classes, methods and other callables."""

import math
import math as m
from collections.abc import Callable
from math import floor, gcd
from math import sqrt as root


class Length:
    def __init__(self, metres: float) -> None:
        self.metres = metres

    def __float__(self) -> float:
        print("float", self.metres)
        return self.metres

    def __floor__(self) -> int:
        return int(self.metres // 1)

    def __ceil__(self) -> int:
        return -int(-self.metres // 1)

    def scaled(self, by: float) -> float:
        return self.metres * by


class Solver:
    solve: Callable[[float], float]

    def __init__(self, solve: Callable[[float], float]) -> None:
        self.solve = solve
        self.rounding: Callable[[float], int] = floor

    def run(self, value: float) -> float:
        return self.solve(value)

    def round(self, value: float) -> int:
        return self.rounding(value)


solver = Solver(math.sqrt)
print(solver.run(16.0), solver.round(2.5))
solver.solve = m.cbrt
print(round(solver.run(27.0), 9))
solver.rounding = math.ceil
print(solver.round(2.5))
solver.solve = Length(2.0).scaled
print(solver.run(4.0))

alias = math.sqrt
print(alias(9.0), alias == root)

table: dict[str, Callable[[float], float]] = {"sqrt": root, "fabs": m.fabs, "scaled": Length(3.0).scaled}
for name, function in table.items():
    print(name, function(4.0))

print(sorted([-3.5, 2.0, -1.0], key=math.fabs), min([-3, 2, -1], key=abs), max([-3.0, 2.0], key=math.fabs))
print(list(map(math.sqrt, [1.0, 4.0])), list(map(math.floor, [1.5, 2.5])), list(map(gcd, [4, 6], [6, 9])))
print(list(filter(math.isfinite, [1.0, math.inf])))
lengths = [Length(4.5), Length(2.25)]
print(list(map(math.sqrt, lengths)), list(map(math.floor, lengths)), [math.ceil(x) for x in lengths])
print([x.metres for x in sorted(lengths, key=math.sqrt)])
print(sum(map(math.sqrt, lengths)), math.fsum(map(Length(2.0).scaled, [1.0, 2.0])))
print(math.prod(map(Length(2.0).scaled, [1.0, 2.0])))
kinds = [int, float]
print([math.sqrt(kind("4")) for kind in kinds])
print([x.metres for x in map(Length, map(math.sqrt, [4.0]))])
choose = math.sin if len(kinds) > 5 else math.sqrt
print(choose(25.0))


class Slot:
    def __init__(self) -> None:
        self.value: float | None = None
        self.function: Callable[[float], float] | None = None


def value_root(slot: Slot) -> float:
    value = slot.value
    if value is not None:
        return math.sqrt(value)
    return 0.0


def apply_slot(slot: Slot) -> float:
    function = slot.function
    if function is None:
        function = slot.function = math.sqrt
    return function(9.0)


slot = Slot()
print(value_root(slot), apply_slot(slot))
slot.value = 4.0
print(value_root(slot))
slot.function = math.fabs
print(apply_slot(slot))


class Num:
    def __init__(self, v: int) -> None:
        self.v = v

    def __index__(self) -> int:
        return self.v

    def index(self) -> int:
        return self.v

    def go(self) -> str:
        return "t"

    def down(self) -> "Num":
        return math.floor(self)

    def __trunc__(self) -> str:
        return "t"

    def __floor__(self) -> "Num":
        return Num(self.v - 1)


num = Num(7)
bound = num.index
print(bound(), math.gcd(num, 14), math.trunc(num), math.floor(num).v)
print(num.go())
down = Num.down
print(down(num).v)
functions: list[Callable[[Num], int]] = [math.factorial, math.isqrt, Num.index]
print([function(num) for function in functions])


def call(f: Callable[..., float], *args: float) -> float:
    return f(*args)


print(call(math.hypot, 3.0, 4.0), call(math.atan2, 0.0, 1.0), call(math.log, 8.0, 2.0))
try:
    call(math.sqrt, -1.0)
except ValueError as e:
    print(type(e).__name__)


class Amount:
    def __init__(self, value: float) -> None:
        self.value = value

    def __float__(self) -> float:
        return self.value

    def __floor__(self) -> "Amount":
        return Amount(math.floor(self.value))

    def __lt__(self, other: "Amount") -> bool:
        print("lt")
        return self.value < other.value

    def __call__(self, x: float) -> float:
        return x + self.value


amounts = [Amount(2.5), Amount(1.5)]
print(math.floor(amounts[0]).value, max(amounts, key=math.sqrt).value)


def pick(flag: bool) -> Callable[[float], float]:
    return Amount(1.0) if flag else math.sqrt


print(pick(True)(4.0), pick(False)(4.0))
makers: list[Callable[[float], object]] = [Amount, math.sqrt, float, math.floor, str]
for make in makers:
    made = make(2.25)
    print(made.value if isinstance(made, Amount) else made)
print(math.sqrt == makers[1], makers[0] == Amount, math.sqrt in makers, makers.index(math.floor))
by: dict[Callable[[float], float], str] = {math.sqrt: "root", math.sin: "sine"}
print(by[math.sqrt], by[math.sin], math.cos in by)


def twice(function: Callable[[float], float]) -> Callable[[float], float]:
    def inner(x: float) -> float:
        return function(function(x))

    return inner


print(twice(math.sqrt)(16.0), twice(math.fabs)(-1.0), twice(Amount(1.0))(1.0))


class Base:
    root = math.sqrt

    @staticmethod
    def apply(function: Callable[[float], float], x: float) -> float:
        return function(x)

    @classmethod
    def make(cls, function: Callable[[float], float] = math.sqrt) -> float:
        return cls.apply(function, 4.0)


held_apply = Base.apply
print(held_apply(math.sqrt, 4.0), Base.make(), Base.make(math.fabs), Base().make(math.trunc))
print(Base.root(16.0))


def replace(solver: Solver) -> None:
    solver.solve = math.exp


# ty takes the attribute as `math.sqrt`, which the call has replaced.
solver.solve = math.sqrt
replace(solver)
print(solver.solve(4.0) == math.exp(4.0), solver.solve == math.exp)
