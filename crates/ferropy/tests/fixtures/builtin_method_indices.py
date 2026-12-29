from collections.abc import Callable, Iterator


class I:
    def __index__(self) -> int:
        print("index")
        return 0


xs = [1, 5]
insert = xs.insert
insert(I(), 2)
print(xs)
pop = xs.pop
print(pop(I()))
index = xs.index
print(index(5, I()))
b = b"abca"
f = b.startswith
print(f(b"a", I()))
c = b.count
print(c(b"a", I()))


class Bad:
    def __index__(self) -> int:
        raise ValueError("bad")


try:
    insert(Bad(), 1)
except ValueError as e:
    print(e)
insert(True, 9)
print(xs, f(b"b", None), f(b"b", 1, I()))


def call(g: Callable[..., object], *args: object) -> None:
    try:
        print(g(*args))
    except TypeError:
        print("TypeError")


call(insert, 1.5, 2)
call(insert, "a", 2)
call(pop, None)
call(f, b"a", 1.0)


def remove(g: Callable[[list[int], int | I], int], value: int | I) -> int:
    return g([1, 2], value)


print(remove(list.pop, I()), remove(list.pop, 1))


class Items:
    def __iter__(self) -> Iterator[int]:
        return iter([7, 8])


extend = xs.extend
extend(Items())
print(xs)
join = b",".join
print(join([b"a", b"b"]))
within = {7, 8, 9}.issuperset
print(within(Items()))


class Bound:
    def __init__(self, name: str) -> None:
        self.name = name

    def __index__(self) -> int:
        print(self.name)
        return 0


starts: list[int | Bound] = [Bound("start"), 1]
ends: list[Bound] = [Bound("end"), Bound("end")]
print(list(map(b"abc".find, [b"a", b"b"], starts, ends)))
strip = b" aba ".strip
print(strip(), strip(None), strip(b" a"))
