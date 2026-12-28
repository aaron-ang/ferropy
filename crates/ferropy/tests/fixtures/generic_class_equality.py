from typing import Generic, TypeVar

K = TypeVar("K")


class Key(Generic[K]):
    def __init__(self, k: K) -> None:
        self.k = k

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, Key):
            return NotImplemented
        return self.k == other.k

    def __hash__(self) -> int:
        return hash(self.k)


def show(x: object) -> None:
    if isinstance(x, list):
        print(len(x), x)
    match x:
        case Key(k=3):
            print("three")
        case Key(k=k):
            print("key", k)
        case _:
            print("other")


print(Key(1) == Key(1), Key(1) == Key(2), Key("a") == Key("a"), Key(1) == 1)
print({Key(1): "x"}[Key(1)])
show(Key(3))
show(Key("z"))
show([1, 2])
show(None)
