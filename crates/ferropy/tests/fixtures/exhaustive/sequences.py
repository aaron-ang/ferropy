from show import show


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


def list_item(items: list[int], i: int) -> object:
    return items[i]


def tuple_item(row: tuple[int, ...], i: int) -> object:
    return row[i]


def str_item(text: str, i: int) -> object:
    return text[i]


def bytes_item(data: bytes, i: int) -> object:
    return data[i]


def list_index(items: list[int], i: int, j: int) -> object:
    return items.index(2, i, j)


def tuple_index(row: tuple[int, ...], i: int, j: int) -> object:
    return row.index(2, i, j)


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


def list_slice(items: list[int], i: int | None, j: int | None, k: int | None) -> object:
    return items[i:j:k]


def tuple_slice(row: tuple[int, ...], i: int | None, j: int | None, k: int | None) -> object:
    return row[i:j:k]


def str_slice(text: str, i: int | None, j: int | None, k: int | None) -> object:
    return text[i:j:k]


def bytes_slice(data: bytes, i: int | None, j: int | None, k: int | None) -> object:
    return data[i:j:k]


def list_ends(items: list[int], i: int | None) -> object:
    return items[i:], items[:i]


def tuple_ends(row: tuple[int, ...], i: int | None) -> object:
    return row[i:], row[:i]


def str_ends(text: str, i: int | None) -> object:
    return text[i:], text[:i]


def bytes_ends(data: bytes, i: int | None) -> object:
    return data[i:], data[:i]


HUGE = [2**63 - 1, 2**63, -(2**63), -(2**63) - 1, 2**64, -(2**64)]
positions = [-4, -3, -2, -1, 0, 1, 2, 3, 4, *HUGE]
bounds: list[int | None] = [None, *positions]

for length in range(4):
    items = [1, 2, 3][:length]
    row = (1, 2, 3)[:length]
    text = "a\u00e9\U0001f600"[:length]
    data = b"a\x00\xff"[:length]
    for position in positions:
        print(length, position, show(list_item, items, position), show(tuple_item, row, position))
        print(length, position, show(str_item, text, position), show(bytes_item, data, position))
        print(length, position, show(assign, items, position), show(augment, items, position))
        print(length, position, show(delete, items, position), show(insert, items, position))
        print(length, position, show(pop, items, position))
        for stop in positions:
            print(length, position, stop, show(list_index, items, position, stop))
            print(length, position, stop, show(tuple_index, row, position, stop))
    for lower in bounds:
        print(length, lower, show(list_ends, items, lower), show(tuple_ends, row, lower))
        print(length, lower, show(str_ends, text, lower), show(bytes_ends, data, lower))
        for upper in bounds:
            for step in bounds:
                print(
                    (length, lower, upper, step),
                    show(list_slice, items, lower, upper, step),
                    show(tuple_slice, row, lower, upper, step),
                    show(str_slice, text, lower, upper, step),
                    show(bytes_slice, data, lower, upper, step),
                    show(delete_slice, items, lower, upper, step),
                    show(augment_slice, items, lower, upper, step),
                )
                for size in range(4):
                    values = [7, 8, 9][:size]
                    shown = show(assign_slice, items, lower, upper, step, values)
                    print((length, lower, upper, step), size, shown)
            print(length, lower, upper, show(delete_range, items, lower, upper))
            for size in range(4):
                values = [7, 8, 9][:size]
                print(length, lower, upper, show(assign_range, items, lower, upper, values))
