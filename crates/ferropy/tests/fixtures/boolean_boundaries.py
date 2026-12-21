def f(x: bool | None) -> bool | None:
    return x


def g() -> int | str:
    while True:
        return 1


def h(flag: bool) -> int | str | None:
    if flag:
        return 1


d: dict[str, bool] = {"k": True}
flags: list[bool | None] = [None, False]
print(f(d.get("k")), f(d.get("z")), f(flags[1]), g(), h(False))
ys: list[int] | str = [1, 2]
ys = "ab"
print("a" in ys)


def take(value: bool) -> None:
    print(value)


xs: list[int] = [True]
alias = xs
if isinstance(xs[0], bool):
    alias[0] = 5
    take(xs[0])


def optional(value: bool | None) -> None:
    print(value)


items: list[int | None] = [True]
other = items
if isinstance(items[0], bool):
    other[0] = 7
    optional(items[0])


def returned(values: list[int]) -> bool:
    alias = values
    if isinstance(values[0], bool):
        alias[0] = 9
        return values[0]
    return False


print(returned([True]))


for replacement in [0, 5]:
    values: list[int] = [True]
    alias = values
    if isinstance(values[0], bool):
        alias[0] = replacement
        print(values[0] or False)
        print(values[0] and True)
        print((values[0] and True) or False)
