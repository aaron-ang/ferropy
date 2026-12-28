from collections.abc import Callable
from typing import Generic, ParamSpec, TypeVar

P = ParamSpec("P")
Q = ParamSpec("Q")
R = TypeVar("R")
S = TypeVar("S")


class Task(Generic[P, R]):
    def __init__(self, function: Callable[P, R], *args: P.args, **kwargs: P.kwargs) -> None:
        self.function = function
        self.args = args
        self.kwargs = kwargs
        self.runs = 0

    def run(self) -> R:
        self.runs += 1
        return self.function(*self.args, **self.kwargs)

    def call(self, *args: P.args, **kwargs: P.kwargs) -> R:
        self.runs += 1
        return self.function(*args, **kwargs)


def add(a: int, b: int = 10) -> int:
    return a + b


def greet(name: str, *, loud: bool = False) -> str:
    return name + "!" if loud else name


t = Task(add, 1)
print(t.run() + 1, t.call(2, b=3), t.call(b=1, a=2), t.runs)
greeter = Task(greet, "x", loud=True)
print(greeter.run(), greeter.call("y"), greeter.call("z", loud=True))
print(greeter.args, greeter.kwargs)


class Timed(Task[P, R]):
    def run(self) -> R:
        print("timed")
        return super().run()


print(Timed(add, 4, 5).run())


class Ints(Task[[int, int], int]):
    pass


i = Ints(add, 1, 2)
print(i.run(), i.call(5, 6))


def use(task: Task[[int, int], int]) -> int:
    return task.call(7, 8)


print(use(i), use(Ints(add, 0, 0)))


def anyone(task: Task[..., int]) -> int:
    return task.call(1) + task.run()


print(anyone(t))


def memo(f: Callable[P, R]) -> Callable[P, R]:
    task = {"n": 0}

    def wrapper(*args: P.args, **kwargs: P.kwargs) -> R:
        task["n"] += 1
        return Task(f, *args, **kwargs).run()

    return wrapper


print(memo(add)(3), memo(add)(3, b=4))


class Event(Generic[P]):
    def __init__(self) -> None:
        self.handlers: list[Callable[P, None]] = []

    def on(self, h: Callable[P, None]) -> Callable[P, None]:
        self.handlers.append(h)
        return h

    def fire(self, *args: P.args, **kwargs: P.kwargs) -> None:
        for h in self.handlers:
            h(*args, **kwargs)


class Named(Event[[str]]):
    def fire(self, name: str) -> None:
        print("named", name)
        super().fire(name)


class Loud(Event[P]):
    def fire(self, *args: P.args, **kwargs: P.kwargs) -> None:
        print("loud", len(args), sorted(kwargs))
        super().fire(*args, **kwargs)


def hello(n: str) -> None:
    print("hello", n)


def pair(a: int, b: str = "d") -> None:
    print(a, b)


e = Named()
e.on(hello)
e.fire("x")
e.fire(name="y")


def fire_all(e: Event[[str]]) -> None:
    e.fire("all")


fire_all(e)
l: Loud[[str]] = Loud()
l.on(hello)
fire_all(l)


class Pipe(Generic[P, Q, S]):
    def __init__(self, f: Callable[P, int], g: Callable[Q, S]) -> None:
        self.f = f
        self.g = g

    def first(self, *args: P.args, **kwargs: P.kwargs) -> int:
        return self.f(*args, **kwargs)

    def second(self, *args: Q.args, **kwargs: Q.kwargs) -> S:
        return self.g(*args, **kwargs)

    @classmethod
    def make(cls, f: Callable[P, int], g: Callable[Q, S]) -> "Pipe[P, Q, S]":
        return cls(f, g)

    @staticmethod
    def run(f: Callable[P, S], *args: P.args, **kwargs: P.kwargs) -> S:
        return f(*args, **kwargs)


def f(a: int) -> int:
    return a * 2


def g(a: str, *, n: int) -> str:
    return a * n


p: Pipe[[int], [str, int], int] = Pipe(f, lambda a, n: n)
print(p.first(4) + 1, p.second("ab", 2) + 1)
q = Pipe(f, g)
print(q.second("ab", n=2) + "!", q.first(a=3))


def total(*args: object, **kwargs: object) -> int:
    return len(args) + len(kwargs)


def counted(f: Callable[P, int]) -> Callable[P, int]:
    def g(*args: P.args, **kwargs: P.kwargs) -> int:
        print(total(*args))
        print(total(**kwargs))
        return f(*args, **kwargs)

    return g


@counted
def minus(a: int, b: int) -> int:
    return a - b


print(minus(3, b=1))
