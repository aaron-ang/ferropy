class Adder:
    def __init__(self, base: int) -> None:
        self.base = base

    def __call__(self, n: int, k: int = 1, *rest: int, **named: int) -> int:
        return self.base + n + k + len(rest) * 10 + len(named) * 100


class Loud(Adder):
    def __call__(self, n: int, k: int = 1, *rest: int, **named: int) -> int:
        print("loud")
        return super().__call__(n, k, *rest, **named) * 10


class Holder:
    def __init__(self) -> None:
        self.inner = Adder(5)
        self.items = [Adder(1), Loud(2)]

    def run(self) -> int:
        return self.inner(2) + self(0) + self.items[1](3, k=4)

    def __call__(self, n: int) -> int:
        return n * 100


class Fact:
    def __call__(self, n: int) -> int:
        if n <= 1:
            return 1
        return n * self(n - 1)


class Box[T]:
    def __init__(self, item: T) -> None:
        self.item = item

    def __call__(self, extra: T) -> T:
        print("box", self.item)
        return extra


class Failing:
    def __call__(self, n: int) -> int:
        raise ValueError("bad", n)


class Square:
    def __call__(self, scale: int) -> int:
        return scale * scale


def make() -> Adder:
    print("make")
    return Adder(7)


def show(label: str, value: int) -> int:
    print(label)
    return value


def use(f: Adder) -> int:
    return f(1, k=2)


def apply(shape: Square) -> int:
    return shape(3)


a = Adder(3)


def swap() -> int:
    global a
    a = Adder(100)
    return 1


def catch() -> None:
    try:
        print(Failing()(1))
    except ValueError as error:
        print("caught", error.args)


def loop() -> list[int]:
    return [items[i](i) for i in range(2)]


def local() -> int:
    counter = Fact()
    return counter(4)


items = [Adder(1), Adder(2)]
lo: Adder = Loud(2)

print(a(1))
print(a(1, 2, 3, 4, z=5))
print(a(n=4, k=0))
print(a(swap()))
print(a(1))
print(Holder().run())
print(make()(1))
print(items[0](10))
print(Loud(1)(1))
print(lo(1, k=show("k", 3)))
print(a(show("n", 1), show("k", 2)))
print(use(a))
print(use(Loud(0)))
print(apply(Square()))
print(Fact()(5))
print(Box(1)(2))
print(loop())
print(local())
catch()
