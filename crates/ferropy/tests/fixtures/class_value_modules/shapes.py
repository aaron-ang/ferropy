class Shape:
    sides = 0

    def __init__(self, n: int) -> None:
        self.n = n

    def area(self) -> int:
        return self.n

    @classmethod
    def named(cls, prefix: str) -> str:
        return prefix + cls.__name__


class Square(Shape):
    sides = 4

    def area(self) -> int:
        return self.n * self.n


KINDS = (Shape, Square)
default: type[Shape] = Shape


def change() -> None:
    global default
    default = Square
