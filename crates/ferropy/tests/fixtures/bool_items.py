class Ints:
    def __getitem__(self, key: int) -> int:
        return 4


class Flags:
    def __getitem__(self, key: int) -> bool:
        return True


class Sub(Ints):
    def __getitem__(self, key: int) -> bool:
        return False


def of_objects(x: Ints | Flags) -> int:
    return x[0]


def of_list(x: list[int] | Flags) -> int:
    print(x[0], x[0] + 1, -x[0], [x[0]])
    total = x[0]
    total += x[0]
    print(total)
    return x[0]


def of_subclass(x: Ints) -> int:
    n = x[0]
    print(n, f'{n}', n == 0)
    return n


for ints in (Ints(), Sub()):
    print(of_objects(ints), of_subclass(ints))
print(of_objects(Flags()), of_list(Flags()), of_list([5]))
