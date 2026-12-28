class First:
    def __lt__(self, other: object) -> bool:
        return True


class Low(Exception):
    def __lt__(self, other: object) -> bool:
        return True


def values(a: list[object], b: list[object]) -> bool:
    return a < b


def errors(a: list[Exception], b: list[Exception]) -> bool:
    return a < b


print(values([First()], [1]), values([1], [2]))
print(errors([Low()], [ValueError("x")]))
