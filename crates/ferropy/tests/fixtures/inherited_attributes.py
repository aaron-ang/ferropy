class Node:
    __slots__ = ("next", "value")

    def __init__(self, value: int) -> None:
        self.value = value
        self.next: Node | None = None

    def last(self) -> "Node":
        node = self
        following = node.next
        while following is not None:
            node = following
            following = node.next
        return node

    def text(self) -> str:
        return str(self.value)

    def make(self, value: int) -> "Node":
        return Node(value)


class Named(Node):
    __slots__ = ("name",)

    def __init__(self, value: int, name: str) -> None:
        super().__init__(value)
        self.name = name

    def text(self) -> str:
        return self.name + "=" + super().text()


class Base:
    x: int

    def read(self) -> int:
        return self.x

    def fill(self) -> None:
        self.x = 1


class Late(Base):
    x = 40

    def bump(self) -> None:
        self.x += 1


head = Node(1)
head.next = Named(2, "two")
head.last().next = Node(3)
node: Node | None = head
while node is not None:
    print(node.text())
    node = node.next
print(head.last().value, head.make(4).text())
late = Late()
print(late.read())
late.bump()
print(late.read(), Late.x)
bases: list[Base] = [Late(), Late()]
for b in bases:
    b.fill()
    print(b.x)
objects: list[Node | Base | int] = [head, late, 1, Named(5, "n")]
for o in objects:
    print(isinstance(o, Node), isinstance(o, Named), isinstance(o, Base))
    if isinstance(o, Node):
        print(o.text())
s = {head, late}
print(head in s, Node(1) in s)
def pick(flag: bool) -> Node:
    return Named(1, "p") if flag else Node(0)
print(pick(True).text(), pick(False).text())
both = [Named(1, "l"), Node(2)]
print([n.text() for n in both])


# A method of the base sets what is a property only in the subclass.
class Plain:
    def set(self) -> None:
        if isinstance(self, Doubling):
            self.p = 3

    def tag(self) -> str:
        return "a"


class Doubling(Plain):
    def __init__(self) -> None:
        self.q = 1

    @property
    def p(self) -> int:
        return self.q

    @p.setter
    def p(self, value: int) -> None:
        self.q = value * 2


doubling = Doubling()
doubling.set()
Plain().set()
print(doubling.q, doubling.p, Plain.tag(doubling))


class Doubled(Doubling):
    def __init__(self) -> None:
        super().__init__()
        self.p = 4


class Halved(Doubled):
    @property
    def p(self) -> int:
        return self.q // 2

    @p.setter
    def p(self, value: int) -> None:
        self.q = value


class Stored(Halved):
    def __init__(self) -> None:
        super().__init__()
        self.p = 6


print(Doubled().p, Halved().p, Stored().p)


class Point:
    __slots__ = ("x",)

    def __init__(self) -> None:
        self.x: int = 1


class Shifted(Point):
    __slots__ = ()
    x: int

    def shift(self) -> int:
        self.x = 3
        return self.x + 1


print(Shifted().shift())


class Sized:
    size: float = 0

    def half(self) -> float:
        return self.size / 2


class Small(Sized):
    size = 4


print(Small().half())


class Group:
    parts: list[Sized] = []


class Pair(Group):
    def __init__(self) -> None:
        self.parts = [Small(), Small()]


print(len(Pair().parts))
