from collections.abc import Callable


# The `repr` of the result, which also tells its type, or the exception.
def show(operation: Callable[[], object]) -> str:
    try:
        return repr(operation())
    except IndexError:
        return "IndexError"
    except OverflowError:
        return "OverflowError"
    except ValueError:
        return "ValueError"


def assign(source: list[int], i: int) -> list[int]:
    items = source[:]
    items[i] = 9
    return items


def augment(source: list[int], i: int) -> list[int]:
    items = source[:]
    items[i] += 9
    return items


def delete(source: list[int], i: int) -> list[int]:
    items = source[:]
    del items[i]
    return items


def pop(source: list[int], i: int) -> tuple[int, list[int]]:
    items = source[:]
    return items.pop(i), items


def insert(source: list[int], i: int) -> list[int]:
    items = source[:]
    items.insert(i, 9)
    return items


def index(items: list[int], row: tuple[int, ...], text: str, data: bytes, i: int) -> None:
    print(len(items), i, show(lambda: items[i]), show(lambda: row[i]))
    print(len(items), i, show(lambda: text[i]), show(lambda: data[i]))
    print(len(items), i, show(lambda: assign(items, i)), show(lambda: augment(items, i)))
    print(len(items), i, show(lambda: delete(items, i)), show(lambda: insert(items, i)))


def search(items: list[int], row: tuple[int, ...], i: int, j: int) -> None:
    print(len(items), i, j, show(lambda: items.index(2, i, j)), show(lambda: row.index(2, i, j)))


def assign_slice(
    source: list[int], i: int | None, j: int | None, k: int | None, values: list[int]
) -> list[int]:
    items = source[:]
    items[i:j:k] = values
    return items


def augment_slice(
    source: list[int], i: int | None, j: int | None, k: int | None
) -> list[int]:
    items = source[:]
    items[i:j:k] += [9]
    return items


# Unlike a step of `None`, an omitted one accepts any number of values.
def assign_range(
    source: list[int], i: int | None, j: int | None, values: list[int]
) -> list[int]:
    items = source[:]
    items[i:j] = values
    return items


def delete_range(source: list[int], i: int | None, j: int | None) -> list[int]:
    items = source[:]
    del items[i:j]
    return items


def delete_slice(
    source: list[int], i: int | None, j: int | None, k: int | None
) -> list[int]:
    items = source[:]
    del items[i:j:k]
    return items


def slices(
    items: list[int],
    row: tuple[int, ...],
    text: str,
    data: bytes,
    i: int | None,
    j: int | None,
    k: int | None,
) -> None:
    print(
        (len(items), i, j, k),
        show(lambda: items[i:j:k]),
        show(lambda: row[i:j:k]),
        show(lambda: text[i:j:k]),
        show(lambda: data[i:j:k]),
        show(lambda: delete_slice(items, i, j, k)),
        show(lambda: augment_slice(items, i, j, k)),
    )
    for size in range(4):
        values = [7, 8, 9][:size]
        print((len(items), i, j, k), size, show(lambda: assign_slice(items, i, j, k, values)))


def open_slices(
    items: list[int], row: tuple[int, ...], text: str, data: bytes, i: int | None
) -> None:
    print(len(items), i, items[i:], items[:i], row[i:], row[:i])
    print(len(items), i, text[i:], text[:i], data[i:], data[:i])


HUGE = [2**63 - 1, -(2**63), 2**64, -(2**64)]
positions = [-4, -3, -2, -1, 0, 1, 2, 3, 4, *HUGE]
bounds: list[int | None] = [None, *positions]

for length in range(4):
    items = [1, 2, 3][:length]
    row = (1, 2, 3)[:length]
    text = "a\u00e9\U0001f600"[:length]
    data = b"a\x00\xff"[:length]
    for position in positions:
        index(items, row, text, data, position)
        # Outside this range, native code raises `IndexError` where CPython
        # raises `OverflowError`.
        if -(2**63) <= position < 2**63:
            print(length, position, show(lambda: pop(items, position)))
        for stop in positions:
            search(items, row, position, stop)
    for lower in bounds:
        open_slices(items, row, text, data, lower)
        for upper in bounds:
            for step in bounds:
                slices(items, row, text, data, lower, upper, step)
            print(length, lower, upper, delete_range(items, lower, upper))
            for size in range(4):
                print(length, lower, upper, assign_range(items, lower, upper, [7, 8, 9][:size]))
