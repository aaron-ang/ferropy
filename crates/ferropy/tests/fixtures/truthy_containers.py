def first(items: list[int]) -> int:
    if items:
        return items[0]
    return 0


def bounds(items: list[int]) -> int:
    if items:
        return max(items) + min(items)
    return 0


def total(d: dict[str, int]) -> int:
    n = 0
    if d:
        n = d["a"] + d.get("b", 3)
        for k, v in d.items():
            n += v + len(k)
    return n


def text(items: list[str]) -> str:
    if not items:
        return "none"
    x = sorted(items)[0]
    for i in items:
        x += i
    return x + items[-1]


def flags(items: list[bool]) -> None:
    while items:
        x = items.pop(0)
        print(x)


def numbers(s: set[int]) -> None:
    while s:
        x = s.pop()
        print(x + 1)
    if s:
        return
    s |= {3}
    if s:
        s |= {4}
    print(len(s))


def nested(rows: list[list[int]]) -> None:
    while rows:
        row = rows.pop()
        while row:
            print(row.pop() + 1)
            if not row:
                print("end")


def drain(items: list[int]) -> list[int]:
    out: list[int] = []
    while items:
        out.append(items.pop())
    return out


def optional(items: list[int | None]) -> None:
    while items:
        x = items.pop()
        if x is None:
            print("none")
        elif items:
            print(x + 1, items[-1])


print(first([1]), bounds([1, 2]), total({"a": 1}), text(["q"]))
numbers({5})
nested([[1, 2], []])
optional([True, 2, None])
print(drain([1, 2, 3]))
flags([True, False])
