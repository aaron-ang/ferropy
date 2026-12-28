from ferropy import export


@export
def param[T](x: T) -> object:
    return (T, x)


def pair[T](x: T, y: int = 2) -> tuple[T, int]:
    z: T = x
    return (z, y)


@export
def uses(x: int) -> object:
    return pair(x)


@export
class Box[T]:
    def __init__(self, item: T) -> None:
        self.item = item

    def __class_getitem__(cls, key: object) -> object:
        return (T, key)

    def kind(self) -> object:
        return (T, __class__)

    def both[U](self, other: U) -> object:
        return (T, U, super().__init__.__name__)

    def fail(self, x: int) -> int:
        return x // 0
