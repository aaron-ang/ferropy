class Equal:
    def __init__(self, value: int) -> None:
        self.value = value
        self.asked = 0

    def __eq__(self, other: object) -> bool:
        self.asked += 1
        return isinstance(other, int) and other == self.value


class Bound:
    def __init__(self, value: int) -> None:
        self.value = value

    def __index__(self) -> int:
        print("index", self.value)
        return self.value


def say(n: int) -> int:
    print("say", n)
    return n


def integers() -> None:
    for n in [-7, -6, -1, 0, 1, 2, 3, 9, 10, 11]:
        print(
            n,
            n in range(10),
            n in range(0, 10, 3),
            n in range(1, 10, 3),
            n in range(10, 0),
            n in range(10, 0, -1),
            n in range(9, -8, -3),
            n in range(0, 0),
            n in range(0, 10, -1),
            n not in range(-6, 11, 2),
        )


def others() -> None:
    print(True in range(2), False in range(1, 5), True in range(0, 9, 2))
    print(2.0 in range(3), 2.5 in range(3), -0.0 in range(3), 1e300 in range(3))
    print(float("nan") in range(3), float("inf") in range(3), float("-inf") in range(3))
    print(complex(2, 0) in range(3), complex(2, 1) in range(3))
    found = Equal(2)
    print(found in range(5), found.asked)
    print(Equal(9) in range(3), Equal(9) in range(0))


def mixed(n: int | str | None) -> bool:
    return n in range(3)


def huge() -> None:
    n = 10**18
    print(n - 1 in range(n), n in range(n), 3 in range(0, n, 2), n - 2 in range(0, n, 2))
    print(5 in range(n, 0, -1), 5 in range(n, 0, -2), 0 in range(n, 0, -1))
    big = 10**40
    print(big - 1 in range(big), big in range(big), 7 in range(-big, big, 7))
    print(-big in range(big), 1 in range(big, -big, -3), 2 in range(big, big + 5))
    print(True in range(big), False in range(big, 0, -2))


def evaluation() -> None:
    print(say(1) in range(say(0), say(4)))
    print(say(1) in range(Bound(0), Bound(4)))
    start = 2
    end = 6
    print(start in range(start, end), end in range(start, end))


integers()
others()
print(mixed(1), mixed(4), mixed("a"), mixed(None))
huge()
evaluation()
