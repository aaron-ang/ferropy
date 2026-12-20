# Native functions whose numbers leave native code more than once. Each use
# of one value is one object, as in CPython, and a new value is a new
# object.


def computed(n: int) -> list[int]:
    x = n + 1000
    return [x, x]


def computed_float(f: float) -> list[float]:
    x = f * 2.5
    return [x, x]


def small(n: int) -> list[int]:
    x = n + 1
    return [x, x]


def big(n: int) -> list[int]:
    x = n * 2**70
    return [x, x]


def as_tuple(n: int) -> tuple[int, int]:
    x = n + 1000
    return (x, x)


def alias(n: int) -> list[int]:
    x = n * 1000
    y = x
    return [x, y]


def alias_float(f: float) -> list[float]:
    x = f * 1000.5
    y = x
    return [y, x]


def alias_then_change(n: int) -> list[int]:
    x = n * 1000
    y = x
    x += 1
    return [x, y, y]


def loop_twice(n: int) -> list[int]:
    out = []
    for i in range(n, n + 2):
        out.append(i)
        out.append(i)
    return out


def each_iteration(n: int) -> list[int]:
    out = []
    for i in range(3):
        x = n + i
        out.append(x)
        out.append(x)
    return out


def escape_then_return(n: int, seen: list[int]) -> int:
    x = n + 1000
    seen.append(x)
    return x


def identity(x: int) -> int:
    return x


def passes(n: int) -> list[int]:
    x = n + 1000
    return [x, identity(x)]


def chained(n: int) -> list[int]:
    x = y = n + 1000
    return [x, y]


def chained_store(n: int, out: list[int]) -> int:
    x = out[0] = n + 1000
    return x


class Bag:
    def __init__(self) -> None:
        self.last: object = None

    def __iadd__(self, other: int) -> "Bag":
        self.last = other
        return self


class Holder:
    def __init__(self) -> None:
        self.bag = Bag()


def add_to_attribute(n: int, holder: Holder) -> int:
    x = n + 1000
    holder.bag += x
    return x


def add_to_item(n: int, bags: list[Bag]) -> int:
    x = n + 1000
    bags[0] += x
    return x


# Subclasses whose methods run first and keep the native operand they get,
# which is the object the local holds.
kept: list[object] = []


class Keep(int):
    def __add__(self, other: int) -> int:
        kept.append(other)
        return 0

    def __radd__(self, other: int) -> int:
        kept.append(other)
        return 0

    def __lt__(self, other: int) -> bool:
        kept.append(other)
        return True

    def __gt__(self, other: int) -> bool:
        kept.append(other)
        return True


class KeepFloat(float):
    def __radd__(self, other: float) -> float:
        kept.append(other)
        return 0.0

    def __gt__(self, other: float) -> bool:
        kept.append(other)
        return True


def keep_left(n: int, rhs: int) -> list[int]:
    x = n + 1000
    _ = x + rhs
    return [x]


def keep_right(n: int, lhs: int) -> list[int]:
    x = n + 1000
    _ = lhs + x
    return [x]


def keep_condition(n: int, rhs: int) -> list[int]:
    x = n + 1000
    if x < rhs:
        pass
    return [x]


def keep_comparison(n: int, rhs: int) -> list[int]:
    x = n + 1000
    _ = x < rhs
    return [x]


def keep_chained(n: int, low: int, high: int) -> list[int]:
    x = n + 1000
    _ = low < x < high
    return [x]


def keep_float(f: float, rhs: float) -> list[float]:
    x = f * 1000.5
    _ = x + rhs
    _ = x < rhs
    return [x]


def keep_mixed(n: int, rhs: float) -> list[int]:
    x = n + 1000
    _ = x + rhs
    return [x]


def show_kept(values) -> None:
    print(values, [value is values[0] for value in kept])
    kept.clear()


def same(values) -> list[bool]:
    return [values[i] is values[i + 1] for i in range(len(values) - 1)]


print(computed(1), same(computed(1)))
print(computed_float(1.5), same(computed_float(1.5)))
print(small(1), same(small(1)))
print(big(3), same(big(3)))
print(as_tuple(1), same(as_tuple(1)))
print(alias(2), same(alias(2)))
print(alias_float(2.0), same(alias_float(2.0)))
print(alias_then_change(2), same(alias_then_change(2)))
print(loop_twice(1000), same(loop_twice(1000)))
print(each_iteration(1000), same(each_iteration(1000)))
seen = []
returned = escape_then_return(1, seen)
print(returned, seen[0] is returned)
print(passes(1), same(passes(1)))
print(chained(1), same(chained(1)))
out = [0]
returned = chained_store(1, out)
print(returned, out[0] is returned)
holder = Holder()
returned = add_to_attribute(1, holder)
print(returned, holder.bag.last is returned)
bags = [Bag()]
returned = add_to_item(1, bags)
print(returned, bags[0].last is returned)
show_kept(keep_left(1, Keep(5)))
show_kept(keep_right(1, Keep(5)))
show_kept(keep_condition(1, Keep(5)))
show_kept(keep_comparison(1, Keep(5)))
show_kept(keep_chained(1, Keep(5), Keep(5)))
show_kept(keep_float(1.5, KeepFloat(5)))
show_kept(keep_mixed(1, KeepFloat(5)))
show_kept(keep_left(1, 5) + keep_mixed(1, 5.0))
