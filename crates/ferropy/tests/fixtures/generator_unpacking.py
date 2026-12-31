from collections.abc import Callable, Generator, Iterator


def count(n: int) -> Iterator[int]:
    while n:
        yield n
        n -= 1


def bad() -> Iterator[int]:
    yield 1
    raise ValueError("bad")


def add(*xs: int) -> int:
    return sum(xs)


held = [iter([1, 2, 3])]
print([*count(2), *held[0]], (*count(3), 0), {*count(1)})
print(add(*count(4)))
print(*count(2), sep="-")
a, *b = count(4)
print(a, b)
c, d = count(2)
print(c, d)
try:
    print([0, *bad()])
except ValueError as error:
    print(error)
r = [0, 1, 2]
print([sum(n * m for m in r) for n in r], [list(n * m for m in r) for n in r])
z = [(x for x in range(n)) for n in r]
print([list(x) for x in z])
def trace(function: Callable[[int], Iterator[int]]) -> Callable[[int], Iterator[int]]:
    def wrapper(n: int) -> Iterator[int]:
        print("call", n)
        return function(n)
    return wrapper


@trace
def traced(n: int) -> Iterator[int]:
    while n:
        yield n
        n -= 1


def gather(*its: Iterator[int], **named: Iterator[int]) -> int:
    return sum(sum(i) for i in its) + sum(sum(i) for i in named.values())


print(list(count(3)))
print(gather(count(2), iter([1]), z=count(1)))
g = (n for n in range(3))
held = [g, g]
print(next(held[0]), next(held[1]), next(g))
(walrus := count(1))
print(list(walrus))

a = b = iter([1, 2])
print(next(a), next(b))
match count(1):
    case None:
        pass
    case other:
        print(list(other))


def outer() -> Generator[Iterator[int], None, Iterator[int]]:
    yield iter([1])
    yield count(2)
    return iter([5])


def delegate() -> Generator[Iterator[int]]:
    last = yield from outer()
    print("last", list(last))


for item in delegate():
    print(list(item))
print([list(x) for x in map(count, [1, 2])])
print(sorted([iter([2]), iter([1])], key=lambda i: next(i))[0] is None)
