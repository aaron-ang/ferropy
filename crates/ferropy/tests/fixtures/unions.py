def find(xs: list[int], target: int) -> int | None:
    for i in range(len(xs)):
        if xs[i] == target:
            return i
    return None


def mixed(flag: bool) -> int | str:
    if flag:
        return 1
    return "one"


r = find([1, 2], 2)
if r is not None:
    print(r + 1)
print(mixed(True))
