from collections.abc import Callable

calls: list[str] = []


def cache(function: "Callable[[Fib, int], int]") -> "Callable[[Fib, int], int]":
    memory: dict[int, int] = {}

    def inner(self: "Fib", n: int) -> int:
        if n not in memory:
            memory[n] = function(self, n)
        return memory[n]

    return inner


def swap(function: "Callable[[Fib, int], int]") -> "Callable[[Fib, int], int]":
    calls.append("swap")
    return lambda self, n: -n


class Fib:
    step = 1

    @cache
    def run(self, n: int) -> int:
        calls.append(f"run {n}")
        if n < 2:
            return n
        return self.run(n - 1) + self.run(n - 2)

    @swap
    def gone(self, n: int) -> int:
        return n

    @classmethod
    def build(cls) -> int:
        return cls().run(5)

    @staticmethod
    def other(fib: "Fib") -> int:
        return fib.gone(3)


print(Fib().run(10), Fib().run(10), Fib().gone(4), Fib.build(), Fib.other(Fib()))
print(calls)
