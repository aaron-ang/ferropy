class Sink:
    def __init__(self) -> None:
        self.xs: list[Item] = []


class Item:
    def __init__(self, n: int, sink: Sink, mode: int) -> None:
        self.n = n
        self.sink = sink
        self.mode = mode

    def __lt__(self, other: "Item") -> bool:
        xs = self.sink.xs
        if self.mode > 0:
            xs.append(self)
        if self.mode == 1:
            del xs[::2]
        if self.mode == 2:
            del xs[:]
        if self.mode == 3:
            xs[:] = []
        if self.mode == 4:
            xs.pop()
        if self.mode == 5:
            xs *= -1
        if self.mode == 6:
            del xs[0]
        if self.mode == 0:
            xs *= 0
        return self.n < other.n


def main() -> None:
    for mode in range(7):
        s = Sink()
        s.xs = [Item(2, s, mode), Item(1, s, mode)]
        try:
            s.xs.sort()
            print(mode, "no error", [i.n for i in s.xs])
        except ValueError:
            print(mode, "ValueError")


main()
