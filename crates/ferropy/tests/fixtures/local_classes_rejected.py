# Each run of a class statement in a function makes a class of its own.
from dataclasses import dataclass


class Base:
    def value(self) -> int:
        return 0

    def add(self) -> None:
        pass


def make(n: int) -> Base:
    class Derived(Base):
        size = n
        added: list[int] = []

        def value(self, extra: int = n) -> int:
            return self.size * 100 + extra * 10 + len(self.added)

        def add(self) -> None:
            self.added.append(n)

    return Derived()


def run(n: int) -> str:
    class Stop(Exception):
        pass

    if n == 0:
        raise Stop("inner")
    try:
        return run(n - 1)
    except Stop:
        return f"own {n}"
    except Exception as error:
        return f"other {n} {error}"


def pair(n: int) -> object:
    @dataclass
    class Pair:
        a: int = n

    return Pair()


first, second = make(1), make(2)
second.add()
print(first.value(), second.value(), type(first) is type(second), type(first))
print(run(1))
print(pair(1) == pair(1), pair(1), pair(2))
