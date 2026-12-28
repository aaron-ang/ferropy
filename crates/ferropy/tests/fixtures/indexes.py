class Missing(Exception):
    pass


class Position:
    def __init__(self, n: int) -> None:
        self.n = n

    def __index__(self) -> int:
        return self.n


class Flag:
    def __index__(self) -> int:
        return True


class Counter:
    def __init__(self) -> None:
        self.calls = 0

    def __index__(self) -> int:
        self.calls += 1
        return 1


class Shrink:
    def __init__(self, xs: list[int]) -> None:
        self.xs = xs

    def __index__(self) -> int:
        self.xs.pop()
        return 0


class Gap:
    def __index__(self) -> int:
        raise Missing("gap")


class Huge:
    def __index__(self) -> int:
        return 2**70


class Loud:
    def __init__(self, n: int) -> None:
        self.n = n

    def __index__(self) -> int:
        print("index", self.n)
        return self.n


def loud(n: int) -> Loud:
    print("make", n)
    return Loud(n)


def sequence() -> list[int]:
    print("sequence")
    return [1]


class Box:
    def __init__(self) -> None:
        self.s = "ab"
        self.t: tuple[int, ...] = (1,)


class Hold:
    def __init__(self) -> None:
        self.items: list[int] = [4, 5, 6]

    def __index__(self) -> int:
        print("hold", self.items)
        return 2


def bump(xs: list[int]) -> int:
    xs.append(7)
    return len(xs)


def zero_steps(xs: list[int]) -> None:
    try:
        print(xs[Loud(0) : Loud(1) : 0])
    except ValueError:
        print("zero step")
    try:
        print("abc"[Loud(0) : Loud(1) : Loud(0)])
    except ValueError:
        print("zero step")


def main() -> None:
    zero_steps([1, 2])
    xs: list[int] = [10, 20, 30]
    print(xs[Position(1)], (4, 5, 6)[Position(2)], "abc"[Position(0)], b"xyz"[Position(1)])
    print(xs[Flag()], xs[Position(-1)])
    print(xs[Position(1):], xs[:Position(2)], xs[Position(0):Position(2)])
    print("abcd"[Position(1):Position(3)], b"abcd"[:Position(1)])
    print(xs[Position(-5):Position(99)], xs[Huge():], xs[:Huge()])
    print([i for i in range(Position(3))], [i for i in range(Position(1), Position(4))])
    print([i for i in range(Position(4), Position(0), -1)], [i for i in range(Flag())])
    print("ab" * Position(2), Position(2) * [7], [1] * Counter())
    try:
        print(xs[Huge()])
    except IndexError:
        print("IndexError")
    try:
        print("ab" * Huge())
    except OverflowError:
        print("OverflowError")
    try:
        print(xs[Gap()])
    except Missing:
        print("missing")
    xs[Position(0)] = 9
    xs[Position(1)] = xs[Position(2)]
    print(xs)
    counter = Counter()
    ys = [1, 2, 3]
    ys[counter] = 5
    print(ys, counter.calls)
    again = Counter()
    zs = [1, 2, 3]
    zs[again] += 10
    print(zs, again.calls)
    shrink = [1, 2, 3]
    print(shrink[Shrink(shrink)], shrink)
    print(xs[Hold()], bump(xs), xs[Hold()])
    repeated = [1]
    repeated *= Position(2)
    print(repeated, Position(0) * "ab")
    print(xs[Loud(0):Loud(3):Loud(1)], "abcd"[Loud(1):Loud(4):Loud(2)])
    print((1, 2, 3)[Loud(0):Loud(2):Loud(1)], b"abcd"[Loud(0):Loud(3)])
    print(loud(2) * sequence(), sequence() * loud(2), loud(2) * "ab", loud(1) * b"x")
    ws = [1, 2, 3, 4]
    del ws[Loud(0):Loud(3):Loud(2)]
    ws[Loud(0):Loud(1)] = [8]
    print(ws)
    box = Box()
    box.s *= Position(2)
    box.t *= Position(2)
    print(box.s, box.t)
    texts: dict[str, str] = {"k": "xy"}
    texts["k"] *= Position(3)
    print(texts["k"])
    local = "q"
    local *= Position(2)
    raw = b"z"
    raw *= Position(2)
    print(local, raw)


main()
