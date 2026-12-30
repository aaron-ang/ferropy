from typing import Generic, TypeVar

T = TypeVar("T")


class Node:
    def __init__(self, value: int, next: "Node | None" = None) -> None:
        self.value = value
        self.next = next


class Slot:
    def __init__(self) -> None:
        self.value: int | str = 1
        self.number: int | float = 1

    @property
    def flipped(self) -> int | str:
        self.change()
        return self.value

    def change(self) -> None:
        self.value = "changed" if self.value == 1 else 1
        self.number = 1.5


class Box(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item


def total(node: Node) -> int:
    result = node.value
    following = node.next
    while following is not None:
        node.next = None
        result += following.value
        following = following.next
    return result


def local(slot: Slot) -> None:
    value = slot.value
    if isinstance(value, int):
        slot.change()
        print(value * 2, slot.value)
    flipped = slot.flipped
    if isinstance(flipped, int):
        print(flipped + 1, slot.flipped)


# These uses take every value that the attribute can hold.
def tagged(slot: Slot) -> None:
    if isinstance(slot.number, int):
        slot.change()
        print(slot.number * 2)
    if isinstance(slot.value, str):
        slot.change()
        print(slot.value, isinstance(slot.value, str), slot.value is None)


class Stack(Generic[T]):
    def __init__(self) -> None:
        self.items: list[T] = []

    def push(self, item: T) -> None:
        self.items.append(item)

    def pop(self) -> T:
        if not self.items:
            raise IndexError("empty")
        return self.items.pop()


def generic(numbers: Box[int], words: Box[str], both: Box[int | None]) -> None:
    numbers.item = 5
    words.item = "b"
    print(numbers.item + 1, words.item + "c")
    item = both.item
    if item is not None:
        both.item = None
        print(item + 1, both.item is None)


print(total(Node(1, Node(2, Node(3)))))
local(Slot())
tagged(Slot())
generic(Box(1), Box("a"), Box(2))
stack: Stack[int] = Stack()
stack.push(4)
print(stack.pop() + 1)
