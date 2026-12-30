from typing import Callable


class Position:
    def __init__(self, n: int) -> None:
        self.n = n

    def __index__(self) -> int:
        print("index", self.n)
        return self.n


class Child(Position):
    pass


class Yes:
    def __index__(self) -> int:
        return True


class Fails:
    def __index__(self) -> int:
        raise KeyError("index")


class Shrinks:
    def __init__(self, xs: list[int]) -> None:
        self.xs = xs

    def __index__(self) -> int:
        self.xs.pop()
        return 0


def told(name: str, n: int | Position) -> int | Position:
    print(name)
    return n


def items() -> list[int]:
    print("items")
    return [5, 6, 7, 8]


def subscripts(i: int | Position | Yes) -> None:
    xs = [10, 20, 30, 40]
    print(xs[i], (4, 5, 6)[i], "abc"[i], b"xyz"[i])
    xs[i] = 21
    print(xs)
    xs[i] += 1
    print(xs)
    del xs[i]
    print(xs)


def slices(i: int | Position, j: int | None | Position, k: Position | None) -> None:
    xs = [1, 2, 3, 4, 5]
    print(xs[i:], xs[:j], xs[k:], xs[i:j], xs[i:4:i], xs[k:j:i])
    print("abcde"[i:j], b"abcde"[j:], (1, 2, 3)[:k])
    xs[i:j] = [9]
    print(xs)
    del xs[i:k]
    print(xs)
    print(items()[told("lower", 0) : told("upper", i) : told("step", i)])


def augmented(i: int | Position, j: Position | None) -> None:
    xs = [1, 2, 3, 4]
    xs[told("lower", i) : told("upper", 3)] += items()
    print(xs)
    xs[i:j] *= 2
    print(xs)
    xs[:j:1] += [0]
    print(xs)


def ranges(i: int | Position | Yes, j: int | Position) -> None:
    print(list(range(i)), [n for n in range(i, j)], list(range(j, i, -1)))
    for n in range(told("start", 0), told("stop", j)):
        print(n)


def methods(i: int | Position, j: int | Position) -> None:
    xs = [1, 2, 3, 2]
    print(xs.index(2, i), xs.index(2, i, j), xs.index(2, 0, j), (1, 2).index(2, i))
    print(xs.pop(i), xs)
    xs.insert(i, 7)
    print(xs)
    print(int("11", told("base", j)))


def searches(i: int | Position, j: int | None | Position, k: Position | None) -> None:
    print(b"banana".find(b"a", i), b"banana".count(b"a", i, j), b"banana".rfind(b"a", k))
    print(b"banana".startswith(b"an", i), b"banana".index(97, i, j), b"banana".find(i))
    print("banana".find("a", i), "banana".count("a", i, j), "banana".rfind("a", k, j))
    print("banana".endswith("na", i), "banana".startswith(("an", "na"), i, j))


def needles(needle: bytes | int | Position, i: int | Position) -> None:
    print(b"banana".find(needle, i), b"banana".count(needle))


def convert_the_bound_first(start: int | Position) -> None:
    print(b"abca".find(Position(97), start))


def search_by(
    find: Callable[[bytes, Position, int | Position], int], start: int | Position
) -> None:
    print(find(b"abca", Position(97), start))


def search_text(find: Callable[[str, str, Position | None], int], start: Position | None) -> None:
    print(find("abca", "a", start))


def optional_bounds(i: Position | None, j: Position | None) -> None:
    xs = [1, 2, 3, 4, 5]
    print(xs[i:j], xs[i::j], (1, 2, 3)[:j], "abcde"[i:], b"abcde"[:j])
    print("banana".find("a", i), "banana".rfind("a", i, j), "banana".count("a", None, j))
    print("banana".index("a", i), "banana".rindex("a", i, None), "banana".startswith("b", i, j))
    print("banana".endswith(("a", "n"), i, j), b"banana".endswith((b"a", b"n"), i, j))
    print(b"banana".find(b"a", i), b"banana".rfind(97, i, j), b"banana".count(b"a", None, j))
    print(b"banana".index(b"a", i), b"banana".find(Position(97), i, j))
    xs[i:j] = [7, 8]
    xs[i:j] += [9]
    print(xs)
    del xs[i:j]
    print(xs)


def widths(i: int | Position) -> None:
    print("ab".center(i, "-"), "ab".ljust(i) + "|", "ab".zfill(i), "\t".expandtabs(i) + "|")
    print("a,b,c".split(",", i), "aaa".replace("a", "b", i), "a b c".rsplit(maxsplit=i))
    print(b"ab".rjust(i), b"ab".zfill(i), b"a,b,c".split(b",", i), b"abc".hex("-", i))
    print(bytes(i), b"aaa".replace(b"a", b"b", i))


def sources(source: int | Position | list[int]) -> None:
    print(bytes(source))


def call(function: Callable[[list[int], int | Position], int], i: int | Position) -> None:
    print(function([1, 2, 3], i))


def failures(i: int | Fails) -> None:
    xs = [1, 2]
    try:
        print(xs[i])
    except KeyError:
        print("item")
    try:
        print(xs[i:])
    except KeyError:
        print("slice")
    try:
        print(list(range(i)))
    except KeyError:
        print("range")
    try:
        print(xs.pop(i), xs)
    except KeyError:
        print("pop", xs)
    try:
        print(b"ab".find(b"b", i))
    except KeyError:
        print("find")
    try:
        print("ab".center(i))
    except KeyError:
        print("center")
    try:
        xs[i] = 3
        print(xs)
    except KeyError:
        print("store", xs)


def shrinks(xs: list[int], i: int | Shrinks) -> None:
    print(xs[i], xs[i:], xs)
    xs[i] += 1
    print(xs.pop(i), xs)
    xs.insert(i, 4)
    print(xs.index(4, i), xs)


def main() -> None:
    subscripts(1)
    subscripts(True)
    subscripts(Position(1))
    subscripts(Yes())
    slices(1, 3, None)
    slices(Position(1), None, Child(3))
    slices(Child(2), Position(4), Position(3))
    augmented(1, None)
    augmented(Position(1), Position(2))
    ranges(2, 4)
    ranges(Yes(), Position(3))
    methods(1, 3)
    methods(Child(1), Position(3))
    searches(1, None, Position(2))
    searches(Position(2), Position(6), None)
    needles(b"an", 1)
    needles(97, Position(2))
    needles(Position(97), Position(2))
    convert_the_bound_first(0)
    convert_the_bound_first(Position(1))
    search_by(bytes.find, 0)
    search_by(bytes.find, Position(1))
    search_text(str.find, None)
    search_text(str.find, Position(1))
    optional_bounds(None, None)
    optional_bounds(Position(1), Child(4))
    optional_bounds(None, Position(5))
    widths(5)
    widths(Position(2))
    sources(2)
    sources(Position(2))
    sources([1, 2])
    call(list.pop, 1)
    call(list.pop, Position(0))
    shrinks([1, 2, 3], 0)
    xs = [1, 2, 3, 4, 5, 6, 7, 8, 9]
    shrinks(xs, Shrinks(xs))
    failures(0)
    failures(Fails())
    try:
        print([1][:: told("step", Position(0))])
    except ValueError:
        print("zero step")
    try:
        print([1][Position(0) : 1 : told("step", 0)])
    except ValueError:
        print("zero step")


main()
