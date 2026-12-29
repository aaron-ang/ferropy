from collections.abc import Iterator


class Items:
    def __init__(self, *items: int) -> None:
        self.items = items

    def __iter__(self) -> Iterator[int]:
        print("iter", self.items)
        return iter(list(self.items))


class Steps:
    def __init__(self, last: int) -> None:
        self.at = 0
        self.last = last

    def __iter__(self) -> "Steps":
        print("iter", self.last)
        return self

    def __next__(self) -> int:
        if self.at == self.last:
            raise StopIteration
        self.at += 1
        return self.at


def steps(last: int) -> Iterator[int]:
    return Steps(last)


def say(n: int) -> int:
    print("say", n)
    return n


def order() -> None:
    print(min(Items(2, 1), default=say(0), key=lambda n: -n))
    print(max(steps(3), default=say(0)))
    print(sorted(Items(2, 3, 1), reverse=say(1) == 1))
    print(sorted(steps(3), key=lambda n: -n, reverse=say(1) == 1))


def builtins() -> None:
    print(sum(Items(1, 2), say(10)), sum(steps(2), start=say(10)))
    print(list(enumerate(Items(5, 6), say(1))))
    print(list(enumerate(start=say(1), iterable=steps(2))))
    print(list(zip(Items(1), steps(1), Items(say(3)), strict=say(1) == 1)))
    print(list(map(lambda a, b: a + b, Items(1, 2), Items(say(3), 4))))
    print(list(filter(None, Items(0, 1))))
    print(dict.fromkeys(Items(1, 2), say(3)))


def sets() -> None:
    base = {1}
    print(len(base.union(Items(2), Items(say(3)), steps(say(4)))))
    print(base.intersection(Items(1), Items(say(1))))
    base.update(steps(2), Items(say(3)))
    base.difference_update(Items(1), steps(say(2)))
    print(base)


order()
builtins()
sets()
