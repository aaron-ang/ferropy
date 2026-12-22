def extend_from(dst: list[int], src: list[int]) -> None:
    dst.append(src[0])


def returned(xs: list[int]) -> list[int]:
    return xs


def take(xs: list[int]) -> int:
    print("take", xs)
    return xs.pop()


def replace(dst: dict[str, int], src: dict[str, int]) -> None:
    dst["copy"] = src["value"]


def returned_dict(d: dict[str, int]) -> dict[str, int]:
    return d


def consume(d: dict[str, int]) -> int:
    print("consume", d)
    return d["value"]


xs = [3]
extend_from(xs, xs)
ys = returned(xs)
grid = [xs]
xs = [7]
ys.append(take(grid[0]))
print(xs, ys, grid)
grid[0].append(4)
print(xs, ys, grid)

d = {"value": 5}
replace(d, d)
alias = returned_dict(d)
nested = {"inner": d}
d = {"value": 9}
alias["next"] = consume(nested["inner"])
print(d, alias, nested)
nested["inner"]["value"] = 12
print(d, alias, nested)
