class Forward:
    def __index__(self) -> int:
        return 2

    def __mul__(self, other: int) -> int:
        return 90 + other


class Reflected:
    def __index__(self) -> int:
        return 2

    def __rmul__(self, other: int) -> int:
        return 80 + other


class Declines:
    def __index__(self) -> int:
        print("index")
        return 2

    def __mul__(self, other: object) -> list[int]:
        print("mul")
        return NotImplemented

    def __rmul__(self, other: object) -> list[int]:
        print("rmul")
        return NotImplemented


class NoIndex:
    def __rmul__(self, other: list[int]) -> list[int]:
        return NotImplemented


class Base:
    def __index__(self) -> int:
        print("base index")
        return 2


class Handles(Base):
    def __rmul__(self, other: list[int]) -> list[int]:
        return [len(other), 7]


class Joined:
    def __index__(self) -> int:
        return 2

    def __mul__(self, other: list[int]) -> str:
        return f"joined {other}"


def repeat(count: Base) -> None:
    print([1] * count, count * [1])
    xs = [3, 4]
    same = xs
    xs *= count
    print(xs, same)


def main() -> None:
    print([1] * Forward(), "ab" * Forward(), Forward() * 4)
    print(Reflected() * [1], Reflected() * b"x", 5 * Reflected())
    print([1] * Declines(), Declines() * [1])
    print(Joined() * [1])
    xs = [1]
    same = xs
    xs *= Declines()
    print(xs, same)
    repeat(Base())
    repeat(Handles())
    try:
        print([1] * NoIndex())
    except TypeError:
        print("no index")


main()
