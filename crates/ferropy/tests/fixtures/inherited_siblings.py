class Tree:
    kids: list["Tree"]

    def __init__(self) -> None:
        self.kids = []
        self.parent: Tree | None = None


class Tag:
    label: str = "t"
    opt: int | None = None


class Leaf(Tree, Tag):
    pass


class Leaf2(Tag, Tree):
    def __init__(self) -> None:
        super().__init__()
        self.label = "own"
        self.opt = 4


a = Leaf()
b = Leaf2()
a.kids.append(b)
b.parent = a
print(a.label, b.label, Leaf2.label, a.opt, b.opt, len(a.kids))
tags: list[Tag] = [a, b, Tag()]
for t in tags:
    print(t.label, t.opt)
    t.label += "!"
    t.opt = 9
print([t.label for t in tags], [t.opt for t in tags], Tag.label)
