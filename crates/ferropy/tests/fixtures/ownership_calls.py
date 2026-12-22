def extend(dst: list[int], src: list[int]) -> None:
    dst.append(src[0])


def first(xs: list[int], n: int) -> None:
    if n > 0:
        second(xs, n - 1)
    else:
        xs.append(4)


def second(xs: list[int], n: int) -> None:
    if n > 0:
        first(xs, n - 1)
    else:
        xs.append(5)


def retained(xs: list[int]) -> list[int]:
    return xs


def forward(xs: list[int]) -> list[int]:
    return retained(xs)


def rebind(xs: list[int], replace: bool) -> None:
    if replace:
        xs = [7]
    xs.append(6)
    print(xs)


def observe(table: dict[str, int]) -> int:
    return table["value"]


xs = [1]
extend(xs, xs)
first(xs, 3)
print(xs)
alias = forward(xs)
alias.append(9)
print(xs, alias)
rebind(xs, True)
rebind(xs, False)
print(xs)
print(observe({"value": 2}))
