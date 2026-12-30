from collections.abc import Callable, Generator


class Boom(Exception):
    def __init__(self, code: int) -> None:
        super().__init__(code)
        self.code = code


async def n(x: int) -> int:
    return x


class Node:
    def __init__(self, value: int, left: "Node | None" = None, right: "Node | None" = None) -> None:
        self.value = value
        self.left = left
        self.right = right

    async def total(self) -> int:
        result = self.value
        left, right = self.left, self.right
        if left is not None:
            result += await left.total()
        if right is not None:
            result += await total(right)
        return result


async def total(node: Node) -> int:
    return await node.total()


async def a(x: int) -> int:
    return 0 if x <= 0 else await b(x - 1) + await c(x - 1)


async def b(x: int) -> int:
    return 1 if x <= 0 else await c(x - 1)


async def c(x: int) -> int:
    return 2 if x <= 0 else await a(x - 1) + await b(x - 1)


async def later(x: int) -> int:
    return await n(x)


class Shape:
    async def area(self) -> float:
        raise NotImplementedError

    async def describe(self, other: "Shape") -> str:
        return f"{await self.area():.1f} {await other.area():.1f}"


class Square(Shape):
    def __init__(self, side: float) -> None:
        self.side = side

    async def area(self) -> float:
        return self.side * self.side


class Pair(Shape):
    def __init__(self, first: Shape, second: Shape) -> None:
        self.first = first
        self.second = second

    async def area(self) -> float:
        return await self.first.area() + await self.second.area()


class Dog:
    async def speak(self, times: int) -> str:
        return "woof" * times


class Cat:
    async def speak(self, times: int) -> str:
        return "meow" * times


async def speak(animal: Dog | Cat) -> str:
    return await animal.speak(await n(2))


def gen() -> Generator[int, None, None]:
    while True:
        try:
            yield 1
        except Boom as boom:
            print("boom", boom.code)
        except ExceptionGroup as group:
            print("group", len(group.exceptions))


async def outer(callback: Callable[[int], int]) -> int:
    count = 0

    async def bump(by: int) -> int:
        nonlocal count
        count += callback(by)
        return count

    async def down(k: int) -> int:
        if k == 0:
            return await bump(0)
        await bump(k)
        return await down(k - 1)

    await down(3)
    return count


class Loud:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("del", self.name)


async def hold(loud: Loud) -> None:
    print("holding", loud.name)


async def ignore(loud: Loud) -> int:
    print("ignored")
    return 1


async def main() -> str:
    print(await Node(1, Node(2, Node(3)), Node(4)).total())
    print(await a(6), await b(6), await c(6), await later(2))
    shapes: list[Shape] = [Square(2.0), Pair(Square(1.0), Square(3.0))]
    for shape in shapes:
        print(await shape.describe(shapes[0]))
    print(await speak(Dog()), await speak(Cat()))
    g = gen()
    next(g)
    g.throw(Boom(await n(3)))
    g.throw(ExceptionGroup("g", [ValueError(await n(3))]))
    print(await outer(lambda v: v * 2))
    await hold(Loud("a"))
    kept = await ignore(Loud("b"))
    print(kept)
    try:
        await Shape().area()
    except NotImplementedError:
        print("abstract")
    return "ok"


def drive() -> None:
    try:
        main().send(None)
    except StopIteration as stop:
        text: str = stop.value
        print(text)


drive()
x = Loud("sent")
try:
    hold(x).send(None)
except StopIteration:
    print("finished")
animals: list[Shape] = [Square(1.5), Pair(Square(1.0), Square(1.0))]
for animal in animals:
    try:
        animal.area().send(None)
    except StopIteration as stop:
        area: float = stop.value
        print(area)
