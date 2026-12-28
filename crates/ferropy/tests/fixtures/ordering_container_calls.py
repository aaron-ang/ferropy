class Quiet:
    def __init__(self, n: int, tag: str) -> None:
        self.n = n
        self.tag = tag

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Quiet) and self.n == other.n

    def __lt__(self, other: "Quiet") -> bool:
        print("lt", self.tag, other.tag)
        return self.n < other.n


class Plain:
    def __lt__(self, other: "Plain") -> bool:
        print("Plain.lt")
        return False


class Bigger(Plain):
    def __gt__(self, other: "Plain") -> bool:
        print("Bigger.gt")
        return True


class Shy:
    def __lt__(self, other: "Shy") -> bool:
        return NotImplemented


class Boom:
    def __init__(self, n: int) -> None:
        self.n = n

    def __lt__(self, other: "Boom") -> bool:
        raise ValueError("no order")


class Grow:
    def __init__(self, n: int, sink: list["Grow"]) -> None:
        self.n = n
        self.sink = sink

    def __lt__(self, other: "Grow") -> bool:
        self.sink.append(Grow(9, self.sink))
        return self.n < other.n


shared = Quiet(1, "s")
print([shared, Quiet(2, "x")] < [shared, Quiet(3, "y")])
print([shared] < [Quiet(1, "z"), shared])
left: list[Plain] = [Plain()]
right: list[Plain] = [Bigger()]
print(left < right)

try:
    sorted([Shy(), Shy()])
except TypeError:
    print("sorted: TypeError")
try:
    min([Shy(), Shy()])
except TypeError:
    print("min: TypeError")
try:
    print([Shy()] < [Shy()])
except TypeError:
    print("list: TypeError")

try:
    sorted([Boom(1), Boom(2)])
except ValueError:
    print("raised")
booms = [Boom(2), Boom(1)]
try:
    booms.sort()
except ValueError:
    print("raised in sort", len(booms))

sink: list[Grow] = []
sink.append(Grow(2, sink))
sink.append(Grow(1, sink))
try:
    sink.sort()
except ValueError:
    print("modified", len(sink))
