def transfer(xs: list[int]) -> list[int]:
    alias = xs
    xs = [7]
    alias.append(xs[0])
    return alias


def keep_source(xs: list[int]) -> list[int]:
    alias = xs
    print(xs)
    return alias


def transfer_dict(table: dict[str, int]) -> dict[str, int]:
    alias = table
    table = {"value": 9}
    alias["copy"] = table["value"]
    return alias


def observe(xs: list[int]) -> None:
    print(xs)


def through_call(xs: list[int]) -> list[int]:
    alias = xs
    observe(alias)
    return alias


def through_branch(xs: list[int], change: bool) -> list[int]:
    alias = xs
    if change:
        xs.append(4)
    return alias


xs = [1]
print(transfer(xs), xs)
print(keep_source(xs), xs)
table = {"value": 2}
print(transfer_dict(table), table)
print(through_call(xs), xs)
print(through_branch(xs, True), xs)
