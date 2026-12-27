class Shape:
    sides = 0
    count: int = 0

    def __init__(self, name: str) -> None:
        self.name = name
        self.tags: list[str] = []

    def area(self) -> float:
        return 0.0

    def describe(self) -> str:
        return f"{self.name} {self.area():.2f} {self.sides}"

    @property
    def label(self) -> str:
        return "shape " + self.name

    @staticmethod
    def unit() -> str:
        return "cm"

    @classmethod
    def kind(cls) -> int:
        return cls.sides


class Square(Shape):
    sides = 4

    def __init__(self, side: float) -> None:
        super().__init__("square")
        self.side = side

    def area(self) -> float:
        return self.side * self.side

    @property
    def label(self) -> str:
        return "[" + super().label + "]"

    @classmethod
    def kind(cls) -> int:
        return super().kind() * 10


class Cube(Square):
    sides = 6

    def area(self) -> float:
        return super().area() * 6

    @staticmethod
    def unit() -> str:
        return "cm2"


class Blob(Shape):
    pass


def total(shapes: list[Shape]) -> float:
    result = 0.0
    for shape in shapes:
        result += shape.area()
    return result


def show(shape: Shape) -> None:
    print(shape.describe(), shape.label, shape.unit(), shape.kind(), shape.sides)
    shape.tags.append("shown")
    print(len(shape.tags), shape.tags)


def widest(a: Shape, b: Shape | None) -> Shape:
    if b is None:
        return a
    if a.area() < b.area():
        return b
    return a


square = Square(2.0)
cube = Cube(3.0)
blob = Blob("blob")
shapes: list[Shape] = [square, cube, blob, Shape("plain")]
print(total(shapes))
for shape in shapes:
    show(shape)
print(widest(square, cube) is cube, widest(square, None) is square, widest(cube, square).describe())
print(square in shapes, blob == shapes[2], cube == square)
print(isinstance(shapes[0], Square), isinstance(shapes[2], Square), isinstance(shapes[1], Square), isinstance(cube, Shape))
for shape in shapes:
    if isinstance(shape, Cube):
        print("cube", shape.side, shape.area())
    elif isinstance(shape, Square):
        print("square", shape.side)
    else:
        print("other", shape.name)
print(Shape.area(cube), Square.area(cube), Cube.kind(), Square.kind(), Shape.kind(), Cube.unit(), Square.unit())
cube.name = "renamed"
print(shapes[1].name)
