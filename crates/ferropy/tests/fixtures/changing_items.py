from typing import Generic, TypeVar

T = TypeVar('T')


class Alt(Generic[T]):
    def __init__(self, a: T, b: T) -> None:
        self.a = a
        self.b = b
        self.on = False

    def __getitem__(self, key: int) -> T:
        self.on = not self.on
        return self.a if self.on else self.b


class Named(Alt[int]):
    def __getitem__(self, key: int) -> int:
        return 4


class Flip:
    def __init__(self) -> None:
        self.on = False

    def __getitem__(self, key: int) -> int | str:
        self.on = not self.on
        return 1 if self.on else 'changed'


class Fixed(Flip, Generic[T]):
    pass


class Rows(Generic[T]):
    def __init__(self, row: list[T]) -> None:
        self.row = row

    def __getitem__(self, key: int) -> list[T]:
        return self.row


def concrete(x: Fixed[int], rows: Rows[int], row: list[int]) -> None:
    if isinstance(x[0], int):
        print(x[0])
    print(rows[0] == row, rows[0][0] + 1)


def declared(x: Flip, y: list[int | str] | Flip) -> None:
    if isinstance(x[0], int):
        print(x[0])
    if isinstance(y[0], int):
        print(y[0])


def show(x: Alt[int | str]) -> None:
    if isinstance(x[0], int):
        print(x[0])


def plain(x: Alt[int], y: Alt[int] | list[int]) -> None:
    n = x[0] + 1
    print(n, x[0], f'{x[0]}', y[0], y[0] + 1)
    for v in [x[0], y[0]]:
        print(v)


def same(x: Alt[bool], y: Named, expected: bool, number: int) -> None:
    print(x[0] == expected, y[0] == number)


def other(x: Alt[int | None], y: Alt[int]) -> int:
    v = x[0]
    if v is not None and x[0] is None:
        return v + y[0]
    if y[0]:
        return y[0] + 1
    return 0


show(Alt(1, 'b'))
print(other(Alt(1, None), Alt(2, 3)), other(Alt(1, 2), Alt(0, 1)), other(Alt(None, 1), Alt(1, 0)))
plain(Alt(1, 2), Alt(3, 4))
plain(Named(1, 2), [9])
same(Alt(True, False), Named(1, 2), True, 4)
declared(Flip(), Flip())
declared(Flip(), [5])
concrete(Fixed(), Rows([1]), [1])


def shadowed(x: Alt[int]) -> int:
    return x[0] + sum([x[0] + 1 for x in [Alt(1, 2)]])


x: Alt[str] = Alt('a', 'b')
print(x[0], [x[0] for x in [Alt(1.5, 2.5)]], shadowed(Alt(1, 2)))


def rebound(a: Alt[int], b: Alt[str]) -> None:
    x = a
    print(x[0] + 1)
    x = b
    print(x[0] + '!')


rebound(Alt(1, 2), Alt('a', 'b'))


class Quoted(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item

    def __getitem__(self, key: int) -> "T | None":
        return self.item


class Nested(Generic[T]):
    def __init__(self, item: T) -> None:
        self.item = item

    def __getitem__(self, key: int) -> list["T"]:
        return [self.item]


def quoted(x: Quoted[int], y: Nested[int]) -> int:
    v = x[0]
    return y[0][0] + (0 if v is None else v + 1)


print(quoted(Quoted(1), Nested(3)))
