from collections.abc import Iterable, Iterator


class Flaky:
    def __init__(self, n: int) -> None:
        self.n = n
        self.i = 0

    def __iter__(self) -> "Flaky":
        return self

    def __next__(self) -> int:
        if self.i >= self.n:
            raise StopIteration
        self.i += 1
        if self.i == 2:
            raise ValueError("second item")
        return self.i


class Broken:
    def __iter__(self) -> "Broken":
        raise KeyError("no iterator")

    def __next__(self) -> int:
        return 0


class Stops:
    def __init__(self) -> None:
        self.i = 0

    def __iter__(self) -> "Stops":
        return self

    def __next__(self) -> int:
        self.i += 1
        if self.i > 2:
            raise StopIteration("done")
        return self.i


class Wrapper:
    def __init__(self) -> None:
        self.flaky = Flaky(4)

    def __iter__(self) -> Iterator[int]:
        for value in self.flaky:
            yield value


class Pair:
    def __init__(self, n: int) -> None:
        self.n = n
        self.i = 0

    def __iter__(self) -> "Pair":
        return self

    def __next__(self) -> int:
        if self.i >= self.n:
            raise StopIteration
        self.i += 1
        return self.i


def drain(values: Iterable[int]) -> list[int]:
    out: list[int] = []
    for value in values:
        out.append(value)
    return out


def main() -> None:
    flaky = Flaky(3)
    try:
        for value in flaky:
            print("flaky", value)
    except ValueError as err:
        print("caught", err, flaky.i)
    for value in flaky:
        print("resumed", value)

    try:
        for value in Broken():
            print("never", value)
    except KeyError as err:
        print("iter error", err)

    print("stops", [s for s in Stops()])
    try:
        print("wrapped", drain(Wrapper()))
    except ValueError as err:
        print("wrapped caught", err)

    short = Pair(2)
    try:
        a, b, c = short
    except ValueError as err:
        print("few", err, short.i)
    p = Pair(5)
    try:
        x, y = p
    except ValueError as err:
        print("many", err, p.i)

    print("in", 3 in Pair(4), 9 in Pair(4))
    print("star", [*Stops()])


class Failing:
    def __init__(self) -> None:
        self.i = 0

    def __iter__(self) -> "Failing":
        return self

    def __next__(self) -> int:
        self.i += 1
        if self.i == 3:
            raise ValueError("third")
        return self.i


def extra_errors() -> None:
    xs = [0]
    try:
        xs += Failing()
    except ValueError as err:
        print("extend", err, xs)
    ys = [7, 7, 7]
    try:
        ys[0:2] = Failing()
    except ValueError as err:
        print("assign", err, ys)
    zs = [7, 7, 7, 7]
    try:
        zs[::2] = Failing()
    except ValueError as err:
        print("extended", err, zs)
    f = Failing()
    try:
        print(3 in f)
    except ValueError as err:
        print("in", err, f.i)
    g = Failing()
    try:
        print(max(g))
    except ValueError as err:
        print("max", err, g.i)


def advance(it: Iterator[int]) -> None:
    try:
        while True:
            print("advance", next(it))
    except StopIteration as err:
        print("end", err.args)


class Empty:
    def __iter__(self) -> "Empty":
        print("pass")
        return self

    def __next__(self) -> int:
        raise StopIteration


def restart(it: Iterator[int]) -> None:
    print("empty", next(it, 0))
    for value in it:
        print("never", value)


def start(values: Iterable[int]) -> None:
    try:
        it = iter(values)
        print("never", next(it))
    except KeyError as err:
        print("start", err)
    try:
        items = (value + 1 for value in values)
        print("never")
        print("never", next(items))
    except KeyError as err:
        print("start items", err)


def builtin_errors() -> None:
    restart(Empty())
    start(Broken())
    advance(Stops())
    advance(iter([1]))
    f = Failing()
    print("next", next(f), next(f))
    try:
        next(f)
    except ValueError as err:
        print("next raised", err, f.i)
    print("after", next(f, -1), f.i)
    g = Failing()
    print("pair", next(g, 0), next(g, 0))
    try:
        print(next(g, 0))
    except ValueError as err:
        print("default raised", err, g.i)


main()
extra_errors()
builtin_errors()
