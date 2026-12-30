class Node:
    def __init__(self, value: int, next: "Node | None" = None) -> None:
        self.value = value
        self.next = next
        self.pair = [0, 0]
        self.data = b"ab"


class Item:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        print("del", self.name)


class Holder:
    def __init__(self, *items: Item) -> None:
        self.items = items
        self.current: Item | None = None


def note(tag: str, node: Node) -> Node:
    print("note", tag)
    return node


def share(first: Node, second: Node, node: Node) -> bool:
    return first.next is second.next is node


p = Node(1)
q = Node(2)
p.value = q.value = v = 9
print(p.value, q.value, v)
note("a", p).value = note("b", q).pair[0] = p.value + 1
print(p.value, q.pair)
p.next = q.next = r = Node(5)
print(share(p, q, r), p is not q is not r, p is q is r, p is r is not None)
(a, b) = p.value, q.value = 3, 4
print(a, b, p.value, q.value, 0 < p.value < q.value <= r.value)
p.data = q.data = p.data + b"c"
q.data *= 2
print(p.data, q.data[1:3], b"ca" in q.data)


def total(node: Node | None) -> int:
    out = 0
    while (current := node) is not None:
        out += current.value
        node = current.next
    return out


def follow(node: Node) -> int:
    if (n := node.next) is not None and (v := n.value) > 1:
        return v
    return -1


def find(nodes: list[Node], value: int) -> Node | None:
    for node in nodes:
        if node.value == value:
            break
    else:
        return None
    return node


chain = Node(1, Node(2, Node(3)))
print(total(chain), follow(chain), follow(Node(1)), (n := Node(4)).value + n.value)
print([m.value for k in range(3) if (m := Node(k)).value != 1])
print((found := find([p, q], 4)) is q, find([p, q], 8) is None, found is not None)


def drops() -> None:
    holder = Holder(Item("a"), Item("b"))
    holder.items = ()
    print("dropped")
    item = Item("c")
    holder.current = other = item
    item = other = Item("d")
    print("held")
    holder.current = None
    if (w := Item("e")).name:
        print("w")
    w = Item("f")
    del w
    del other
    print("kept")
    del item
    print("end")


drops()
