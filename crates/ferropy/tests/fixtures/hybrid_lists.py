# Native functions that build lists of numbers in local variables, which
# hold their items natively until the list leaves native code. Results,
# identities and tracebacks compare with CPython's. Identity checks use ints
# above 1024, which no release caches.
import builtins
import traceback


def build_sum(n: int) -> int:
    xs: list[int] = []
    for i in range(n):
        xs.append(i % 7 + 100000)
    total = 0
    for x in xs:
        total += x
    return total


def floats(n: int) -> float:
    xs: list[float] = [0.5]
    for i in range(n):
        xs.append(i * 1.5)
    total = 0.0
    for x in xs:
        total += x
    return total + xs[-1] + len(xs)


def mixed_floats(n: int) -> list[float]:
    xs: list[float] = [n, 2.5]
    xs.append(n + 1)
    xs[0] += 0.25
    return [xs[0], xs[1], xs[2], xs[-1] / 2]


def indexes(n: int) -> list[int]:
    xs: list[int] = [n, n + 100000, n * 2**70]
    xs[0] = xs[2] + 1
    xs[-1] += 5
    xs[1] -= n
    return [xs[0], xs[1], xs[-1], xs[-3], len(xs)]


def truth(n: int) -> list[bool]:
    xs = [n]
    full = bool(xs)
    empty: list[int] = []
    out = [full]
    if xs:
        out.append(True)
    if not empty:
        out.append(False)
    while empty:
        empty.pop()
    return out


def read_at(n: int, at: int) -> int:
    xs = [n, n + 1]
    return xs[at]


def write_at(n: int, at: int) -> list[int]:
    xs = [n, n + 1]
    xs[at] = n + 7
    return xs


def bump_at(n: int, at: int) -> list[int]:
    xs = [n]
    xs[at] += 1
    return xs


def grow(values: list[int]) -> None:
    values.append(len(values) * 100000)


def drop(values: list[int]) -> None:
    values.pop()
    values.pop()


def escape_and_mutate(n: int) -> list[int]:
    xs = [n + 100000]
    grow(xs)
    xs.append(n)
    grow(xs)
    return xs


def alias(n: int) -> list[object]:
    xs = [n + 100000, n + 200000]
    ys = xs
    ys.append(n)
    xs.append(n + 1)
    return [xs is ys, xs, ys]


def chained(n: int) -> list[object]:
    xs = ys = [n + 100000]
    xs.append(n)
    return [xs is ys, ys]


def elements(n: int) -> list[int]:
    xs: list[int] = [n + 100000]
    a = xs[0]
    b = xs[0]
    xs.append(a)
    return [a, b, xs[0], xs[1], xs[-1]]


def stores(n: int) -> list[int]:
    a = n + 100000
    xs = [0, 0, a]
    xs[0] = a
    xs[1] = a
    return [a, xs[0], xs[1], xs[2]]


def floats_shared(f: float) -> list[float]:
    a = f * 1000.5
    xs: list[float] = [a, 0.0]
    xs[1] = a
    xs.append(xs[0])
    return [a, xs[0], xs[1], xs[2]]


# CPython folds a display of three or more constants into one constant
# tuple, so equal items are one object.
def folded() -> list[int]:
    xs = [1000, 1000, 1000]
    return [xs[0], xs[1], xs[2]]


def folded_floats() -> list[float]:
    xs: list[float] = [2.5, 2.5, 1000, 1000]
    xs.append(xs[0])
    return xs


def loop_items(n: int) -> tuple[list[int], list[int]]:
    xs = [n + 100000, n + 200000]
    out = []
    for x in xs:
        out.append(x)
    return out, xs


def loop_calls(n: int, seen: list[int]) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        seen.append(x)
    return xs


def loop_sum_then_escape(n: int) -> tuple[int, list[int]]:
    xs = [n + 100000, n + 200000]
    total = 0
    for x in xs:
        total += x
    return total, xs


def grow_while_looping(n: int) -> list[int]:
    xs: list[int] = [n, n + 1]
    for x in xs:
        if x < n + 4:
            xs.append(x + 2)
    return xs


def escape_while_looping(n: int) -> list[int]:
    xs = [n, n + 1, n + 2]
    seen = []
    for x in xs:
        seen.append(x * 10)
        if x == n:
            grow(xs)
    return seen + xs


def shrink_while_looping(n: int) -> int:
    xs = [n, n + 1, n + 2, n + 3]
    total = 0
    for x in xs:
        total += x
        if x == n:
            drop(xs)
    return total


def rebind_while_looping(n: int) -> list[int]:
    xs = [n, n + 1]
    out = []
    for x in xs:
        out.append(x)
        xs = [x * 10]
    return out + xs


def loop_else(n: int) -> list[int]:
    xs = [n, n + 1, n + 2]
    out = []
    for x in xs:
        if x == n + 5:
            break
        out.append(x)
    else:
        out.append(-1)
    for x in xs:
        if x == n + 1:
            break
    else:
        out.append(-2)
    return out


def unbound_len(flag: bool) -> int:
    xs: list[int]
    if flag:
        xs = [1]
    return len(xs)


def unbound_append(flag: bool) -> None:
    xs: list[int]
    if flag:
        xs = [1]
    xs.append(2)


def unbound_loop(flag: bool) -> int:
    xs: list[int]
    if flag:
        xs = [1]
    total = 0
    for x in xs:
        total += x
    return total


def size(n: int) -> int:
    xs = [n, n + 1]
    xs.append(n + 2)
    return len(xs)


def show(n: int) -> None:
    xs = [n, True, n * 2**70, -5]
    print(xs)
    xs.append(False)
    print(xs, xs[1], xs[-1])


def compare(n: int) -> list[bool]:
    xs = [n, n + 1]
    return [xs[0] < xs[1], xs[1] == n + 1, n in xs, xs == [n, n + 1]]


class Keeper:
    def __init__(self) -> None:
        self.kept: object = None

    def __radd__(self, other: int) -> int:
        self.kept = other
        return 0

    def __gt__(self, other: int) -> bool:
        self.kept = other
        return True


def pick(calls: list[int]) -> int:
    calls.append(0)
    return 0


def radd_element(n: int, keeper: Keeper, calls: list[int]) -> list[int]:
    xs = [n + 100000]
    xs[pick(calls)] + keeper
    return xs


def compare_element(n: int, keeper: Keeper, calls: list[int]) -> list[int]:
    xs = [n + 100000]
    if xs[pick(calls)] < keeper:
        xs.append(n)
    return xs


class Held(int):
    def __add__(self, other: object) -> int:
        held.append(other)
        return 0

    def __radd__(self, other: object) -> int:
        held.append(other)
        return 0

    def __gt__(self, other: object) -> bool:
        held.append(other)
        return True


class HeldFloat(float):
    def __add__(self, other: object) -> float:
        held.append(other)
        return 0.0

    def __radd__(self, other: object) -> float:
        held.append(other)
        return 0.0

    def __gt__(self, other: object) -> bool:
        held.append(other)
        return True


held: list[object] = []


def item_left(n: int, rhs: int) -> list[int]:
    xs = [n + 100000]
    xs[0] + rhs
    return xs


def item_right(n: int, rhs: int) -> list[int]:
    xs = [n + 100000]
    rhs + xs[0]
    return xs


def item_condition(n: int, rhs: int) -> list[int]:
    xs = [n + 100000]
    if xs[0] < rhs:
        pass
    return xs


def item_value(n: int, rhs: int) -> list[int]:
    xs = [n + 100000]
    below = xs[0] < rhs
    return xs if below else []


def item_chained(n: int, rhs: int) -> list[int]:
    xs = [n + 100000]
    if 0 < xs[0] < rhs:
        pass
    return xs


def shift(values: list[int], rhs: int) -> int:
    values.insert(0, 7)
    return rhs


def item_escape(n: int, rhs: int) -> list[int]:
    xs = [n + 100000]
    xs[0] + shift(xs, rhs)
    return xs


def item_len(n: int) -> list[int]:
    xs = [n + 100000]
    xs[0] + len(xs)
    return xs


def remember(values: list[int], rhs: int) -> int:
    held.append(values[0])
    return rhs


def item_aug(n: int, rhs: int) -> list[int]:
    xs = [n + 100000]
    xs[0] += remember(xs, rhs)
    return xs


def float_left(f: float, rhs: float) -> list[float]:
    xs = [f * 1000.5]
    xs[0] + rhs
    return xs


def float_right(f: float, rhs: float) -> list[float]:
    xs = [f * 1000.5]
    rhs + xs[0]
    return xs


def float_condition(f: float, rhs: float) -> list[float]:
    xs = [f * 1000.5]
    if xs[0] < rhs:
        pass
    return xs


def loop_left(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        x + rhs
    return xs


def loop_right(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        rhs + x
    return xs


def loop_compare(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        if x < rhs:
            pass
        below = x < rhs
        if below and 0 < x < rhs:
            pass
    return xs


def loop_store_same(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        xs[0] = n + 300000
        x + rhs
    return xs


def loop_store_other(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        xs[1] = n + 300000
        x + rhs
    return xs


def loop_bump(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        xs[-2] += 1
        x + rhs
    return xs


def loop_append(n: int, rhs: int) -> list[int]:
    xs = [n + 100000]
    for x in xs:
        if len(xs) < 3:
            xs.append(n + 200000)
        x + rhs
    return xs


def loop_escape(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        xs.reverse()
        x + rhs
    return xs


def loop_pop(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000, n + 300000]
    for x in xs:
        xs.pop(0)
        x + rhs
    return xs


def loop_alias(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        ys = xs
        ys.insert(0, n)
        x + rhs
        break
    return xs


def loop_len(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        len(xs)
        x + rhs
    return xs


def loop_rebind(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        x + rhs
        x = n + 300000
        x + rhs
    return xs


def loop_aug(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        x += 1
        x + rhs
    return xs


def loop_after(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        pass
    x + rhs
    return xs


def loop_after_store(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        pass
    x + rhs
    xs[1] = n
    x + rhs
    return xs


def loop_new_list(n: int, rhs: int) -> list[int]:
    xs = [n + 100000, n + 200000]
    for x in xs:
        pass
    xs = [n + 300000, n + 400000]
    x + rhs
    return xs


def loop_floats(f: float, rhs: float) -> list[float]:
    xs = [f * 1000.5, f * 2000.5]
    for x in xs:
        x + rhs
        rhs + x
        if x < rhs:
            pass
    return xs


def loop_floats_store(f: float, rhs: float) -> list[float]:
    xs = [f * 1000.5, f * 2000.5]
    for x in xs:
        xs[0] = f
        x + rhs
    return xs


def loop_floats_escape(f: float, rhs: float) -> list[float]:
    xs = [f * 1000.5, f * 2000.5]
    for x in xs:
        xs.reverse()
        x + rhs
    return xs


def located(call) -> tuple[object, ...]:
    held.clear()
    xs = call()
    return xs, list(held), [[value is item for item in xs] for value in held]


def held_by(call, at: int) -> list[bool]:
    held.clear()
    xs = call()
    return [value is xs[at] for value in held]


def identity(value: int) -> int:
    return value


def passes_element(n: int) -> list[int]:
    xs = [n + 100000]
    return [identity(xs[0]), xs[0]]


def extend(n: int) -> list[int]:
    xs = [n]
    xs += [n + 1]
    xs.append(n + 2)
    return xs


def methods(n: int) -> list[int]:
    xs: list[int] = [n + 3, n + 1, n + 2]
    xs.sort()
    last = xs.pop()
    xs.append(last * 100000)
    return xs


def report(call):
    try:
        print(call())
    except Exception as e:
        print(traceback.format_exc())
        tb = e.__traceback__
        while tb is not None:
            print(tb.tb_frame.f_code.co_name, tb.tb_lineno)
            tb = tb.tb_next


def same(values) -> list[bool]:
    return [values[i] is values[i + 1] for i in range(len(values) - 1)]


def fake_len(value: object) -> int:
    print("fake len", value)
    return -1


original_len = builtins.len


def rebound(replacement, call):
    # The traceback module calls `len`, so restore it before reporting.
    if replacement is None:
        del builtins.len
    else:
        builtins.len = replacement
    try:
        return call()
    finally:
        builtins.len = original_len


report(lambda: build_sum(100))
report(lambda: floats(10))
report(lambda: mixed_floats(3))
report(lambda: indexes(3))
report(lambda: truth(3))
for at in [0, 1, -1, -2, 2, -3, 10**20, True]:
    report(lambda: read_at(5, at))
    report(lambda: write_at(5, at))
    report(lambda: bump_at(5, at))
report(lambda: escape_and_mutate(1))
report(lambda: alias(1))
report(lambda: chained(1))
report(lambda: (elements(1), same(elements(1))))
report(lambda: (stores(1), same(stores(1))))
report(lambda: (floats_shared(1.5), same(floats_shared(1.5))))
report(lambda: (folded(), same(folded())))
report(lambda: (folded_floats(), same(folded_floats())))
out, xs = loop_items(1)
print(out, xs, [a is b for a, b in zip(out, xs)])
seen = []
xs = loop_calls(1, seen)
print(seen, xs, [a is b for a, b in zip(seen, xs)])
report(lambda: loop_sum_then_escape(1))
report(lambda: grow_while_looping(1))
report(lambda: escape_while_looping(1))
report(lambda: shrink_while_looping(1))
report(lambda: rebind_while_looping(1))
report(lambda: loop_else(1))
report(lambda: unbound_len(True))
report(lambda: unbound_len(False))
report(lambda: unbound_append(False))
report(lambda: unbound_loop(False))
report(lambda: size(1))
report(lambda: rebound(fake_len, lambda: size(1)))
report(lambda: rebound(None, lambda: size(1)))
globals()["len"] = fake_len
report(lambda: size(1))
del globals()["len"]
report(lambda: size(1))
report(lambda: show(1))
report(lambda: compare(1))
keeper = Keeper()
calls = []
xs = radd_element(1, keeper, calls)
print(xs, keeper.kept is xs[0], calls)
keeper = Keeper()
calls = []
xs = compare_element(1, keeper, calls)
print(xs, keeper.kept is xs[0], calls)
report(lambda: (passes_element(1), same(passes_element(1))))
report(lambda: extend(1))
report(lambda: methods(1))
report(lambda: held_by(lambda: item_left(1, Held(5)), 0))
report(lambda: held_by(lambda: item_right(1, Held(5)), 0))
report(lambda: held_by(lambda: item_condition(1, Held(5)), 0))
report(lambda: held_by(lambda: item_value(1, Held(5)), 0))
report(lambda: held_by(lambda: item_chained(1, Held(5)), 0))
report(lambda: held_by(lambda: item_escape(1, Held(5)), 1))
report(
    lambda: rebound(
        lambda values: shift(values, Held(1)), lambda: held_by(lambda: item_len(1), 1)
    )
)
held.clear()
xs = item_aug(1, Held(5))
print(xs, [value is held[0] for value in held])
report(lambda: held_by(lambda: float_left(1.5, HeldFloat(2.0)), 0))
report(lambda: held_by(lambda: float_right(1.5, HeldFloat(2.0)), 0))
report(lambda: held_by(lambda: float_condition(1.5, HeldFloat(2.0)), 0))
report(lambda: located(lambda: loop_left(1, Held(5))))
report(lambda: located(lambda: loop_right(1, Held(5))))
report(lambda: located(lambda: loop_compare(1, Held(5))))
report(lambda: located(lambda: loop_store_same(1, Held(5))))
report(lambda: located(lambda: loop_store_other(1, Held(5))))
report(lambda: located(lambda: loop_bump(1, Held(5))))
report(lambda: located(lambda: loop_append(1, Held(5))))
report(lambda: located(lambda: loop_escape(1, Held(5))))
report(lambda: located(lambda: loop_pop(1, Held(5))))
report(lambda: located(lambda: loop_alias(1, Held(5))))
report(lambda: located(lambda: loop_rebind(1, Held(5))))
report(lambda: located(lambda: loop_aug(1, Held(5))))
report(lambda: located(lambda: loop_after(1, Held(5))))
report(lambda: located(lambda: loop_after_store(1, Held(5))))
report(lambda: located(lambda: loop_new_list(1, Held(5))))
report(lambda: rebound(lambda values: values.reverse(), lambda: located(lambda: loop_len(1, Held(5)))))
report(lambda: located(lambda: loop_floats(1.5, HeldFloat(2.0))))
report(lambda: located(lambda: loop_floats_store(1.5, HeldFloat(2.0))))
report(lambda: located(lambda: loop_floats_escape(1.5, HeldFloat(2.0))))
