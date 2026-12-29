from shapes import Shape, Square, KINDS
import shapes as sh


def area(k: type[Shape], n: int) -> int:
    return k(n).area()


print(area(Shape, 3), area(Square, 3), area(sh.Square, 2))
for k in KINDS:
    print(k.__name__, k.sides, k.named("q"))
print(sh.KINDS[1](4).area(), sh.default(2).area())
sh.change()
print(sh.default(2).area(), sh.default.sides, sh.default is Square)
