class Root:
    def __init__(self, **rest: int) -> None:
        super().__init__(**rest)
        print("root", rest)

    def visit(self, *path: str) -> str:
        return f"root {path}"


class Sized(Root):
    def __init__(self, *, size: int = 1, **rest: int) -> None:
        super().__init__(**rest)
        self.size = size

    def visit(self, *path: str) -> str:
        return "sized " + super().visit("s", *path)


class Named(Root):
    def __init__(self, *, name: int = 2, **rest: int) -> None:
        super().__init__(**rest)
        self.name = name

    def visit(self, *path: str) -> str:
        return "named " + super().visit("n", *path)


class Both(Sized, Named):
    def __init__(self, extra: int, **rest: int) -> None:
        super().__init__(**rest)
        self.extra = extra


class Plain(Named, Sized):
    pass


def show(x: Root) -> None:
    print(x.visit("a", "b"))
    match x:
        case other:
            print(other is x, other.visit())


b = Both(1, name=5, size=6)
print(b.size, b.name, b.extra)
p = Plain(size=3)
print(p.size, p.name)
first: Root = b
second: Root = p
b.extra = p.size = 9
for item in [first, second]:
    show(item)
print(b.extra, p.size, first is b is not second)
try:
    Both(1, name=3, other=4)
except TypeError:
    print("rejected")
try:
    Plain(wrong=4)
except TypeError:
    print("rejected")


class Mixin:
    def __init__(self, *args: int, **kwargs: int) -> None:
        super().__init__(*args, **kwargs)
        self.log: list[str] = []

    def note(self, text: str) -> None:
        self.log.append(text)


class Core:
    def __init__(self, width: int, height: int = 2) -> None:
        self.width = width
        self.height = height

    def area(self) -> int:
        return self.width * self.height


class Widget(Mixin, Core):
    def __init__(self, width: int, *rest: int) -> None:
        super().__init__(width, *rest)
        self.note("made")

    def area(self) -> int:
        self.note("area")
        return super().area() + 1


w = Widget(3)
v = Widget(3, 4)
print(w.area(), v.area(), w.log, v.log)
if (z := w.area()) > 3:
    print(z, w.log)
