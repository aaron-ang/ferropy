class Base:
    def __init__(self, *names: str, **sizes: int) -> None:
        self.names = [name for name in names]
        self.sizes = {key: size for key, size in sizes.items()}

    def show(self, *rest: int, sep: str = "-", **more: int) -> str:
        total = 0
        for value in rest:
            total += value
        text = ""
        for name in self.names:
            text += name + sep
        return f"{text} {total} {more} {self.sizes}"


class Child(Base):
    def __init__(self, first: str, *names: str, **sizes: int) -> None:
        super().__init__(first, *names, **sizes)
        self.count = len(names)

    def show(self, *rest: int, sep: str = "+", **more: int) -> str:
        return "child:" + super().show(*rest, sep=sep, **more) + str(self.count)


class Explicit(Base):
    def __init__(self, *names: str, **sizes: int) -> None:
        Base.__init__(self, *names, **sizes)

    def show(self, *rest: int, sep: str = "/", **more: int) -> str:
        return Base.show(self, 1, *rest, sep=sep, **more)


class Plain(Base):
    pass


def shown(b: Base) -> None:
    print(b.show(1, 2))
    print(b.show(1, 2, sep="*", a=1, b=2))
    print(b.show())


def direct(c: Child, xs: list[int], kw: dict[str, int]) -> None:
    print(c.show(*xs, sep="", **kw))
    print(c.show(5, *xs, sep="_", **kw))


for b in [Base("a", "b", x=1), Child("a", "b", y=2), Explicit("q", z=1), Plain("p", "r")]:
    shown(b)
direct(Child("z", "w"), [1, 2, 3], {"k": 1})


class Empty:
    pass


class Forwards(Empty):
    def __init__(self, *args: int, **kwargs: int) -> None:
        print("Forwards", args, kwargs)
        super().__init__(*args, **kwargs)
        print("done")


class Names(Empty):
    def __init__(self, *args: int, **kwargs: int) -> None:
        print("Names", args)
        Empty.__init__(self, *args, **kwargs)
        print("done")


class Inherits(Empty):
    pass


def attempt(n: int, k: int) -> None:
    a = [1] * n
    kw = {str(i): i for i in range(k)}
    for which in range(3):
        try:
            if which == 0:
                Forwards(*a, **kw)
            elif which == 1:
                Names(*a, **kw)
            else:
                print(isinstance(Inherits(*a, **kw), Empty))
        except TypeError:
            print("type error", which)


attempt(0, 0)
attempt(1, 0)
attempt(0, 1)
attempt(2, 2)
