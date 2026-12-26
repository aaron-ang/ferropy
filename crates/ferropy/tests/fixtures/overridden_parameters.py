class Base:
    def run(self, a: int, b: float, /, *rest: int, **more: float) -> str:
        return f"base {a} {b} {rest} {more}"

    def two(self, *rest: float) -> str:
        return f"two {rest}"

    def opt(self, a: int, key: int = 1) -> str:
        return f"opt {a} {key}"

    def named(self, **sizes: int) -> str:
        return f"named {sizes}"


class All(Base):
    def run(self, *rest: float, **more: float) -> str:
        return f"all {rest} {more}"

    def two(self, *rest: float, size: float = 1.5) -> str:
        return f"one {size} {rest}"

    def opt(self, a: int, *rest: int, **kw: int) -> str:
        return f"rest {a} {rest} {kw}"

    def named(self, *, width: int = 3, **sizes: int) -> str:
        return f"width {width + 1} {sizes}"


class First(Base):
    pass


def step(n: int) -> int:
    print("step", n)
    return n


def go(b: Base) -> None:
    print(b.run(step(1), step(2), step(3), k=step(4)))
    print(b.two(), b.two(step(1)), b.two(1.5, 2))
    print(b.opt(step(1), key=step(2)))
    print(b.named(), b.named(width=step(5), x=1))


def flip(b: All) -> None:
    print(b.run(1, 2), b.two(3), b.opt(1, 2, z=3))


go(Base())
go(All())
go(First())
flip(All())
