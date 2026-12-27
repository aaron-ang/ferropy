class Bag:
    def __init__(self, *items: int, **tags: str) -> None:
        self.items = [item for item in items]
        self.tags = tags

    def add(self, first: int, *rest: int, scale: int = 1, **more: str) -> int:
        self.items += [first * scale, *rest]
        for key, value in more.items():
            self.tags[key] = value
        return len(rest)

    def forward(self, *args: int, **values: int) -> int:
        return self.add(*args) + self.static(*args, **values)

    def position(self, /, x: int, *more: int) -> tuple[int, ...]:
        return (x, *more)

    def names(self, **values: int) -> dict[str, int]:
        return values

    @classmethod
    def make(cls, *items: int, **tags: str) -> "Bag":
        return cls(*items, **tags)

    @classmethod
    def product(cls, x: int, y: int = 1, **values: int) -> int:
        return x * y + len(values)

    @staticmethod
    def static(*items: int, **values: int) -> int:
        return len(items) * 10 + len(values)


class Range:
    def __init__(self, low: int, high: int = 2) -> None:
        self.low = low
        self.high = high


class Empty:
    pass


numbers = [7, 8]
tags: dict[str, str] = {"a": "x"}
bag = Bag(1, 2, color="red")
print(bag.items, bag.tags, bag.add(3, 4, 5, scale=2, size="big"))
print(bag.add(*numbers), bag.add(1, *numbers), bag.forward(1, 2, b=3), bag.items, bag.tags)
print(bag.position(5), bag.position(*numbers), bag.position(1, *numbers, 9))
made = Bag.make(*numbers, 9, **tags)
print(made.items, made.tags, Bag(**tags).tags, Bag(*numbers).items)

values: dict[str, int] = {"self": 1, "cls": 2}
operands: dict[str, int] = {"x": 4}
bounds: dict[str, int] = {"low": 1, "high": 5}
print(bag.names(**operands), bag.static(*numbers, **values), Bag.static(**values))
print(Bag.product(**operands), bag.product(*numbers), Bag.product(*numbers, z=1))
print(Range(**bounds).high, Range(*[4], **{"high": 6}).high)


def fails(run: int) -> None:
    try:
        if run == 0:
            bag.names(**values)
        elif run == 1:
            Bag.product(**values)
        elif run == 2:
            Range(**operands)
        elif run == 3:
            Range(*[x for x in range(3)])
        elif run == 4:
            Range(*[x for x in range(0)])
        elif run == 5:
            bag.position(*[x for x in range(0)])
        else:
            Range(1, **bounds)
    except TypeError:
        print("type error", run)


for run in range(7):
    fails(run)


def items(count: int) -> list[int]:
    print("items", count)
    return [0 for _ in range(count)]


def keywords(count: int) -> dict[str, int]:
    print("keywords", count)
    return {str(i): i for i in range(count)}


def empty(first: int, second: int) -> None:
    try:
        print(Empty(*items(first), **keywords(second)) is not None)
    except TypeError:
        print("type error")


empty(0, 0)
empty(1, 0)
empty(0, 2)
