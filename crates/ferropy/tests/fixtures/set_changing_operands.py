from collections.abc import Iterator


def grows(s: set[int], first: list[int]) -> Iterator[int]:
    for n in first:
        yield n
    s.add(100)
    s.add(101)
    yield 100
    s.discard(1)
    yield 1
    yield 101


def clears(s: set[int], first: list[int]) -> Iterator[int]:
    for n in first:
        yield n
    s.clear()
    yield 1
    yield 2


def adds(s: set[int]) -> Iterator[int]:
    yield 1
    s.add(100)
    yield 100


def closes(s: set[int]) -> Iterator[int]:
    try:
        yield 9
        yield 1
    finally:
        s.add(100)


def show(name: str, s: set[int], result: set[int]) -> None:
    print(name, sorted(result), sorted(s))


def run(kind: int) -> None:
    def base() -> set[int]:
        return {1, 2, 3}

    def source(s: set[int]) -> Iterator[int]:
        if kind == 0:
            return grows(s, [2])
        if kind == 1:
            return clears(s, [2, 9])
        if kind == 2:
            return grows(s, [])
        if kind == 3:
            return clears(s, [])
        if kind == 4:
            return adds(s)
        return closes(s)

    s = base()
    show("union", s, s.union(source(s)))
    s = base()
    show("intersection", s, s.intersection(source(s)))
    s = base()
    show("intersection many", s, s.intersection(source(s), [1, 2, 100]))
    s = base()
    show("intersection later", s, s.intersection([1, 2, 100], source(s)))
    s = base()
    show("difference", s, s.difference(source(s)))
    s = base()
    show("difference many", s, s.difference([3], source(s)))
    s = base()
    show("symmetric", s, s.symmetric_difference(source(s)))
    s = base()
    print("superset", s.issuperset(source(s)), sorted(s))
    # CPython 3.11 reads the whole operand before it looks at the emptied set.
    if kind != 1:
        s = {1, 2}
        print("subset", s.issubset(source(s)), sorted(s))
    s = base()
    print("disjoint", s.isdisjoint(source(s)), sorted(s))
    s = {7}
    print("disjoint other", s.isdisjoint(source(s)), sorted(s))
    s = base()
    s.update(source(s))
    show("update", s, s)
    s = base()
    s.update([5], source(s))
    show("update many", s, s)
    s = base()
    s.intersection_update(source(s))
    show("intersection update", s, s)
    s = base()
    s.difference_update(source(s))
    show("difference update", s, s)
    s = base()
    s.symmetric_difference_update(source(s))
    show("symmetric update", s, s)


for kind in range(6):
    run(kind)
