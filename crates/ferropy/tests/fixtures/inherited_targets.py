class Base:
    def __init__(self, name: str) -> None:
        self.name = name
        self.link: Base | None = None

    def run(self, *steps: int, **options: int) -> str:
        return f"{self.name} base {steps} {options}"

    @classmethod
    def make(cls, *parts: str) -> str:
        return f"make {parts}"

    @staticmethod
    def join(*parts: str, end: str = ".") -> str:
        return f"{parts}{end}"


class Left(Base):
    def run(self, *steps: int, **options: int) -> str:
        return "left " + super().run(0, *steps, **options)

    @classmethod
    def make(cls, *parts: str) -> str:
        return "left " + super().make("x", *parts)


class Right(Base):
    def run(self, *values: int, **others: int) -> str:
        return "right " + str(len(values)) + str(len(others))


def total(first: Base, *others: Base, **named: Base) -> str:
    text = first.run(1, 2, a=3)
    for other in others:
        text += " | " + other.run()
    for key, value in named.items():
        text += " | " + key + value.run(9)
    return text


print(total(Left("l"), Right("r"), Base("b"), z=Left("m")))
print(Left.make("p"), Base.make(), Right.make("q", "s"))
print(Left("n").join("a", "b", end="!"), Right.join())
items: list[Base] = [Left("one"), Right("two")]
print(total(*items))
table: dict[str, Base] = {"first": Right("k")}
print(total(**table))


def walk(start: Base | None) -> None:
    while (node := start) is not None:
        print(node.name, node.run(1))
        start = node.link


a: Base = Left("a")
b: Base = Right("b")
a.link = end = b
walk(a)
print(a is not b is end, a.link is b, end is b is a.link)


def kind(node: Base) -> str:
    match node.link:
        case None:
            return "leaf"
        case other:
            return "parent of " + other.run()


print(kind(a), kind(b))
both: dict[str, Base] = {"x": a, "y": b}
match both:
    case {"x": found, **rest}:
        print(found.run(), len(rest))
match (a, b):
    case (left, right):
        print(left.run(), right.run())


last: Base = Right("unset")


class Counter(Base):
    made = 0

    def __init__(self, *names: str) -> None:
        global last
        super().__init__(*names)
        Counter.made = self.size = len(names)
        last = Left("from counter")


print(Counter("only").size, Counter.made)
try:
    Counter()
except TypeError:
    print("missing")
try:
    Counter("a", "b")
except TypeError:
    print("too many")
