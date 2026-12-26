from collections.abc import Generator, Iterator


class Tree:
    def __init__(self, value: int) -> None:
        self.value = value
        self.children: list[Tree] = []

    def __del__(self) -> None:
        print("del")

    def walk(self) -> Iterator[int]:
        yield self.value
        for child in self.children:
            yield from child.walk()

    def pairs(self, *extra: int) -> Generator[tuple[int, int]]:
        for item in extra:
            yield self.value, item

    @classmethod
    def many(cls, n: int) -> Iterator["Tree"]:
        for i in range(n):
            yield cls(i)

    @staticmethod
    def count(n: int) -> Iterator[int]:
        try:
            yield n
        finally:
            print("closed")

    @property
    def values(self) -> Iterator[int]:
        yield self.value


def build() -> Tree:
    root = Tree(1)
    root.children.append(Tree(2))
    root.children.append(Tree(3))
    root.children[0].children.append(Tree(4))
    return root


def main() -> None:
    root = build()
    for value in root.walk():
        print(value)
    print([p for p in root.pairs(5, 6)])
    walk = root.walk()
    del root
    print("kept")
    for value in walk:
        print(value)
    del walk
    print("released")
    for tree in Tree.many(2):
        print(tree.value)
    g = Tree.count(3)
    print([v for v in g])
    del g
    print("end")
    for value in Tree(9).values:
        print(value)


main()
