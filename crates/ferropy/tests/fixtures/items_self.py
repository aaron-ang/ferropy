from typing import Self


class Node:
    def __init__(self, n: int) -> None:
        self.n = n
        self.kids: list[Node] = []

    def __contains__(self, other: Self) -> bool:
        return other.n < self.n

    def __getitem__(self, key: int) -> Self:
        self.n += key
        return self

    def __setitem__(self, key: Self, value: Self) -> None:
        self.n = key.n + value.n

    def __delitem__(self, key: Self) -> None:
        self.n -= key.n


class Other:
    def run(self, a: Node, b: Node) -> bool:
        a[a] = b
        del a[b]
        return a[1] in b


a, b = Node(3), Node(5)
print(a in b, b in a, a[2].n)
a[b] = b
print(a.n)
del a[b]
print(a.n, Other().run(a, b), a.n)
