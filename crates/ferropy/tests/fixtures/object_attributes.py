class Cell:
    def __init__(self, v: int) -> None:
        self.v = v
        self.next: Cell | None = None

    def following(self) -> "Cell | None":
        return self.next


class Chain:
    limit = 2

    def __init__(self) -> None:
        self.head: Cell | None = None
        self.items: list[int] = []
        self.cells: list[Cell] = []
        self.text = ""
        self.n = 0
        self.ratio: float = 1
        self.maybe: int | None = None
        self.by: dict[str, list[int]] = {}

    def push(self, v: int) -> None:
        cell = Cell(v)
        cell.next = self.head
        self.head = cell

    def pop(self) -> int:
        head = self.head
        if head is None:
            return -1
        self.head = head.next
        return head.v

    def drain(self) -> None:
        head = self.head
        while head is not None:
            print("drain", head.v)
            self.head = head.next
            head = self.head

    def make(self) -> int:
        self.items.append(100)
        self.items = [i for i in self.items]
        return len(self.items)

    def grow(self, n: int = limit) -> None:
        self.items.append(self.make())
        for x in self.items:
            if len(self.items) < 6:
                self.items.append(x + n)
        self.items[0] = self.make()
        self.items[self.make() - 1] += self.make()

    def inc(self) -> int:
        maybe = self.maybe
        if maybe is not None:
            maybe += 1
            self.maybe = maybe
            return maybe + 1
        self.maybe = 0
        return 0

    def add(self, key: str, v: int) -> None:
        if key not in self.by:
            self.by[key] = []
        self.by[key].append(v)
        self.text += key + ";"


c = Chain()
c.push(1)
c.push(2)
c.push(3)
print(c.pop(), c.head is not None)
c.drain()
print(c.pop())
c.grow()
print(c.items)
print(c.inc(), c.inc(), c.inc())
c.add("a", 1)
c.add("a", 2)
c.add("b", 3)
print(c.by, c.text, f"{c.ratio} {c.n:03d} {c.by['a'][1]}")
c.n = True
print(c.n, c.n + 1)
c.ratio += 1
print(c.ratio, c.ratio / 2)
c.cells = [Cell(i) for i in range(4)]
c.cells[1].next = c.cells[2]
first = c.cells[1].following()
if first is not None:
    first.v += 40
    first.next = first
print([cell.v for cell in c.cells], max(c.cells, key=lambda cell: cell.v).v)


class Wide:
    def __init__(self, inner: Chain) -> None:
        self.inner = inner

    def chain(self) -> Chain:
        return self.inner


w = Wide(c)
w.inner.items = [1, 2, 3]
w.chain().items[1] = 9
w.inner.n += 4
w.chain().text += "!"
print(w.inner.items, c.n, c.text, w.inner.cells[2].next is first)


class Uses:
    total = 0

    def bump(self) -> None:
        Uses.total += 1

    def early(self, n: int) -> str:
        if n > 1:
            return "big"
        return "small"


Uses().bump()
Uses().bump()
print(Uses.total, Uses().early(3), Uses().early(0))
a, b = Cell(1), Cell(2)
a.v, b.v = b.v, a.v
print(a.v, b.v)
(a if a.v > 1 else b).v = 77
print(a.v, b.v)
x: Cell | str = "s" if a.v > 1000 else a
print(x if isinstance(x, str) else x.v)
del x


def many(*, first: Cell, second: Cell) -> bool:
    return first is second


print(many(first=a, second=a), many(second=a, first=b))
