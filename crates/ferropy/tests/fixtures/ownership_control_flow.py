def branch(xs: list[int], take: bool) -> list[int]:
    count = len(xs)
    alias = xs
    if take and count > 0:
        alias.append(xs[0])
        return alias
    else:
        return xs


def join(xs: list[int], take: bool) -> list[int]:
    if take:
        alias = xs
    else:
        alias = [7]
    print(xs)
    return alias


def loop(xs: list[int], stop: bool) -> list[int]:
    alias = xs
    for i in range(3):
        alias = xs
        if stop and i == 1:
            break
        xs = [i]
        if i == 0:
            continue
        alias.append(xs[0])
    print(xs)
    return alias


def while_loop(xs: list[int]) -> list[int]:
    i = 0
    alias = xs
    while i < 3:
        alias = xs
        xs = [i]
        i += 1
        if i == 2:
            continue
        alias.append(i)
    print(xs)
    return alias


def nested(xs: list[int]) -> list[list[int]]:
    result = [xs, xs]
    xs.append(8)
    return result


def immutable(n: int, text: str) -> tuple[int, str]:
    count = n + 1
    value = text
    value += text
    return count, value


def optional(text: str | None) -> str:
    if text is None:
        return "missing"
    return text


def tagged(value: list[int] | str) -> str:
    if isinstance(value, str):
        return value
    return f"{value}: {len(value)}"


def arguments(xs: list[int]) -> None:
    print(xs, nested(xs), xs)
    print(f"{xs} {nested(xs)} {xs}")


def unpack(xs: list[int], ys: list[int]) -> tuple[list[int], list[int]]:
    xs, ys = ys, xs
    return xs, ys


def format_spec(xs: list[int]) -> str:
    xs.append(len(xs))
    return ""


def formatted(xs: list[int]) -> str:
    return f"{xs!s:{format_spec(xs)}}"


def controls(take: bool) -> None:
    xs = [1, 2]
    print(branch(xs, take), xs)
    print(join(xs, take), xs)
    print(loop(xs, take), xs)


controls(False)
controls(True)
xs = [1]
print(while_loop(xs), xs)
print(nested(xs), xs)
print(immutable(1208925819614629174706176, "rust"))
print(optional(None), optional("python"))
print(tagged("text"), tagged(xs))
arguments(xs)
print(unpack(xs, xs), xs)

print(formatted(xs), xs)


def selected(xs: list[int], ys: list[int], take: bool) -> list[int]:
    return xs if take else ys


left = [1]
right = [2]
selected(left, right, False).append(7)
selected(left, right, True).append(8)
print(left, right)
