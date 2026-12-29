from collections.abc import Iterator


class Box:
    def __iter__(self) -> Iterator[int]:
        return iter([7, 8])


class Base:
    pass


class Up(Base):
    def __iter__(self) -> Iterator[int]:
        print("up")
        return iter([1, 2])


class Down(Base):
    def __iter__(self) -> Iterator[int]:
        return iter([2, 1])


def flag(value: bool) -> bool:
    print("flag", value)
    return value


def after_arguments(items: Up | Down) -> None:
    print(sorted(items, reverse=flag(True)))
    print(sorted({0}.union(items, [int(flag(False))])))
    print(max(items, default=int(flag(True))))


def siblings(items: Up | Down) -> list[int]:
    first, second = items
    return [first, second, *items, *sorted(items)] + [i for i in items]


def total(items: list[int] | tuple[int, ...] | set[int] | Box) -> int:
    n = 0
    for i in items:
        n += i
    return n + len([i for i in items])


def chars(items: str | list[str]) -> str:
    out = ""
    for c in items:
        out += c
    return out


def main() -> None:
    print(total([1, 2]), total((3,)), total({4}), total(Box()))
    after_arguments(Up())
    after_arguments(Down())
    print(siblings(Up()), siblings(Down()))
    print(chars("abc"), chars(["x", "yz"]))


main()
