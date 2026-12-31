import math
from collections.abc import Callable


class Amount:
    def __init__(self, value: float) -> None:
        self.value = value

    def __float__(self) -> float:
        return self.value

    def __floor__(self) -> int:
        return int(self.value) - 100


class Box:
    def __init__(self, function: Callable[[float], float]) -> None:
        self.function: Callable[[float], float] = function
        self.value: float | None = None

    def run(self, x: float) -> float:
        return self.function(x)


def native(function: Callable[[float], float], x: float) -> float:
    return function(x)


def names(functions: list[Callable[[float], float]]) -> list[str]:
    scope = {"functions": functions, "math": math}
    return eval("[f.__name__ + str(f is math.sqrt) for f in functions]", scope)


def interpreted(name: str) -> Callable[[float], float]:
    return getattr(math, name)


def narrowed(box: Box) -> float:
    if box.value is not None:
        return math.sqrt(box.value)
    box.function = math.sqrt
    return box.function(9.0)


def computed(amounts: list[Amount]) -> object:
    return eval("[math.floor(a) for a in amounts], sorted(map(math.sqrt, amounts))", {"math": math, "amounts": amounts})


# A generator reads a variable when the call iterates it, after a later argument
# assigns the variable.
def assigned_later() -> None:
    x = 1.0
    print(math.dist((x for _ in range(1)), [x := 3.0]), x)
    print(math.prod((x for _ in range(2)), start=(x := 5.0)), x)
    print(math.sumprod((x for _ in range(1)), [x := 2.0]) if hasattr(math, "sumprod") else None)
    n = 1
    print(sum((n for _ in range(2)), (n := 3)), n)
    print(max((n for _ in range(2)), default=(n := 4)), n)
    print(sorted((n for _ in range(2)), reverse=bool(n := 5)), n)
    print({0}.union((n for _ in range(2)), [n := 6]) == {0, 6}, n)
    print(dict(((str(n), n) for _ in range(2)), a=(n := 7)), n)


def main() -> None:
    assigned_later()
    print(native(interpreted("sqrt"), 4.0), native(math.fabs, -4.0))
    print(names([math.sqrt, math.sin, interpreted("sqrt")]))
    print(interpreted("sqrt") == math.sqrt, interpreted("sin") == math.sqrt)
    box = Box(math.fabs)
    print(box.run(-2.0), narrowed(box), box.run(16.0))
    box.function = interpreted("trunc")
    print(box.run(2.5))
    amounts = [Amount(2.5), Amount(1.25)]
    print(computed(amounts), list(map(math.floor, amounts)))
    print(sorted([-3.0, 2.0], key=interpreted("fabs")), list(map(interpreted("sqrt"), amounts)))
    print({math.sqrt: 1}[interpreted("sqrt")])


main()
