def outer(n: int) -> int:
    x = 1

    def g(v: int) -> int:
        return v + x * 100 + n * 10

    first = g(n)
    x = 2
    n = 3
    return first * 1000 + g(n)


def derived(n: int) -> int:
    x = n

    def g() -> int:
        return x

    first = g()
    x = n * 2
    return first + g()


def passthrough(n: int) -> int:
    k = 1

    def leaf(v: int) -> int:
        return v + k + n

    def mid(v: int) -> int:
        return leaf(v) * 10

    first = mid(n)
    k = 2
    n = n + 5
    return first + mid(n)


def optional(n: int | None) -> str:
    x = n

    def leaf() -> str:
        return str(x) + str(n)

    def mid() -> str:
        return leaf() + '!'

    first = mid()
    x = None
    n = 7
    return first + mid()
