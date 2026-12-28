from collections.abc import Callable


class Vector:
    def __init__(self, x: int) -> None:
        self.x = x

    def __neg__(self) -> "Vector":
        return Vector(-self.x)

    def __pos__(self) -> "Vector":
        return Vector(self.x + 100)

    def __invert__(self) -> int:
        return ~self.x

    def __abs__(self) -> int:
        return self.x * self.x


class Shifted(Vector):
    def __pos__(self) -> "Vector":
        return Vector(self.x - 1)


v = Vector(-3)
print((-v).x, (+v).x, ~v, abs(v), abs(-v))


def flip(a: Vector) -> Vector:
    return -a


def magnitude(a: Vector) -> int:
    return abs(a) + ~a


print(flip(Shifted(2)).x, (+Shifted(2)).x, magnitude(Shifted(4)), magnitude(v))


class Sign:
    def __neg__(self) -> int:
        return True

    def __invert__(self) -> int:
        return False


def keep(a: int) -> int:
    return a


sign = Sign()
kept = [-sign, ~sign]
print(-sign, ~sign, keep(-sign), kept)


def measure(function: Callable[[Vector], int], vector: Vector) -> int:
    return function(vector)


print(measure(abs, v), measure(abs, Shifted(5)))
