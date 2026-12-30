from shapes import Shape


class Box(Shape):
    def area(self, scale: int = 1) -> int:
        return self.size * scale


s = Shape(3)
b = Box(4)
f = s.area
g = b.area
print(f(), g(2), Shape.area(b), Shape.unit(), Box.square(5).size)
h = Shape.square
print(h(6).size, h == Shape.square, f == s.area, g != f)
u = b.unit
print(u(), Box.area(b, 3))
