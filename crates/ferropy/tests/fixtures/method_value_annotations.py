from collections.abc import Callable, Generator


class A:
    pass


class Factory:
    def make(self) -> A:
        return A()

    def size(self) -> int:
        return 3


class Calls:
    def __call__(self) -> int:
        return 9


def call(f: Callable[[], A] | int) -> str:
    if isinstance(f, int):
        return "int"
    return type(f()).__name__


calls: list[Callable[[Callable[[], A] | int], str]] = [call]
print(calls[0](Factory().make), calls[0](A), calls[0](2))


def count(f: Callable[[], int] | str) -> int:
    if isinstance(f, str):
        return 0
    return f()


counts: list[Callable[..., int]] = [count]
print(counts[0](Factory().size), counts[0]([1].copy().pop), counts[0](Calls()), counts[0]("a"))


def gen() -> Generator[int, Callable[[], int] | None, None]:
    while True:
        got = yield 1
        if got is not None:
            print(got())


def outer() -> Generator[int, Callable[[], int] | None, None]:
    yield from gen()


g = outer()
next(g)
g.send(Factory().size)
g.send([5].pop)
g.send(Calls())
g.send(None)
