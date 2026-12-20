def first(xs: list[int]) -> int:
    return xs[0]


def lookup(table: dict[int, int]) -> int:
    return table[0]


def head(pair: tuple[int, int]) -> int:
    return pair[0]


def pass_containers(n: int) -> int:
    total = 0
    for i in range(n):
        xs = [i, 1]
        table = {0: i}
        pair = (i, 2)
        total += first(xs) + lookup(table) + head(pair)
    return total


if __name__ == "__main__":
    print(pass_containers(10000000))
