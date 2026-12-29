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


show(Alt(1, 'b'))
plain(Alt(1, 2), Alt(3, 4))
plain(Named(1, 2), [9])
same(Alt(True, False), Named(1, 2), True, 4)
declared(Flip(), Flip())
declared(Flip(), [5])
concrete(Fixed(), Rows([1]), [1])
