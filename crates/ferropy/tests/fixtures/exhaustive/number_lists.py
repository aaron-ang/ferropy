from show import show


# A function that keeps a list of numbers to itself can hold the numbers
# without Python objects, so these build their lists from a display.
def item(a: int, b: int, i: int) -> object:
    items: list[int] = [a + 1, b + 1, a + b]
    return items[i]


def store(a: int, b: int, i: int) -> object:
    items: list[int] = [a + 1, b + 1, a + b]
    items[i] = a * b
    first = items[0]
    return first, items[1], items[2], len(items), items


def augment(a: int, b: int, i: int) -> object:
    items: list[int] = [a + 1, b + 1, a + b]
    items[i] += a
    items[i] -= b
    items[i] *= 3
    return items[0], items[1], items[2], items


def floor_div(a: int, b: int, i: int) -> object:
    items: list[int] = [a + 1, b + 1, a + b]
    items[i] //= b
    return items


def modulo(a: int, b: int, i: int) -> object:
    items: list[int] = [a + 1, b + 1, a + b]
    items[i] %= b
    return items


def grow(a: int, b: int, count: int) -> object:
    items: list[int] = [a]
    while len(items) < count:
        items.append(items[-1] * b + len(items))
    total = 0
    for value in items:
        total += value
    return total, len(items), "full" if items else "empty", items


def grow_in_loop(a: int, b: int, count: int) -> object:
    items: list[int] = [a, b]
    seen = 0
    for value in items:
        seen += value
        if len(items) < count:
            items.append(value + 1)
            items[0] = seen
    return seen, items


def keep_copy(a: int, b: int, i: int) -> object:
    items: list[int] = [a, b, a]
    kept = items[i]
    items[i] = kept + 1
    kept += 5
    return kept, items


def float_item(x: float, y: float, i: int) -> object:
    items: list[float] = [x + 1.0, y * 2.0, x - y]
    return items[i]


def float_store(x: float, y: float, i: int) -> object:
    items: list[float] = [x + 1.0, y * 2.0, x - y]
    items[i] = x * y
    items[i] += y
    total = 0.0
    for value in items:
        total += value
    items.append(total)
    return total, len(items), items


def float_divide(x: float, y: float, i: int) -> object:
    items: list[float] = [x + 1.0, y * 2.0, x - y]
    items[i] /= y
    return items


def float_floor_div(x: float, y: float, i: int) -> object:
    items: list[float] = [x + 1.0, y * 2.0, x - y]
    items[i] //= y
    return items


def float_modulo(x: float, y: float, i: int) -> object:
    items: list[float] = [x + 1.0, y * 2.0, x - y]
    items[i] %= y
    return items


positions = [-4, -3, -2, -1, 0, 1, 2, 3, 2**62, -(2**62), 2**63, -(2**63) - 1, 2**64]
numbers = [0, 1, -1, 7, 2**30, 2**62, -(2**63), 2**63 - 1, 2**64]
for first in numbers:
    for second in numbers:
        for position in positions:
            print(
                (first, second, position),
                show(item, first, second, position),
                show(store, first, second, position),
                show(augment, first, second, position),
                show(floor_div, first, second, position),
                show(modulo, first, second, position),
                show(keep_copy, first, second, position),
            )
        for size in range(6):
            shown = show(grow, first, second, size), show(grow_in_loop, first, second, size)
            print((first, second, size), shown)

floats = [0.0, -0.0, 0.5, -1.5, 2.0**53, 1e308, float("inf"), float("nan")]
for x in floats:
    for y in floats:
        for position in positions:
            print(
                (x, y, position),
                show(float_item, x, y, position),
                show(float_store, x, y, position),
                show(float_divide, x, y, position),
                show(float_floor_div, x, y, position),
                show(float_modulo, x, y, position),
            )
