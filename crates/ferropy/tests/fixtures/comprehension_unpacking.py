exec("pass")


def listed(xs: list[list[int]]) -> list[int]:
    return [*x for x in xs]


def as_set(xs: list[list[int]]) -> set[int]:
    return {*x for x in xs}


def as_generator(xs: list[list[int]]) -> int:
    g = (*x for x in xs)
    return sum(1 for _ in g)


def loop(xs: list[list[int]]) -> int:
    total = 0
    for v in (*x for x in xs):
        total += v
    return total


def augmented(xs: list[list[int]]) -> list[int]:
    out: list[int] = []
    out += (*x for x in xs)
    return out


def call(xs: list[list[int]]) -> int:
    return sum((*x for x in xs))


print(listed([[1, 2], [3]]), sorted(as_set([[1, 2], [2]])), as_generator([[1], [2, 3]]))
print(loop([[1, 2], [3]]), augmented([[4], [5]]), call([[1, 2]]))
