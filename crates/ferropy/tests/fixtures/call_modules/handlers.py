class Handler:
    def __init__(self, base: int) -> None:
        self.base = base

    def __call__(self, n: int, k: int = 1, *rest: int, **named: int) -> int:
        return self.base + n + k + len(rest) * 10 + len(named) * 100


class Holder:
    def __init__(self) -> None:
        self.inner = Handler(20)


handler = Handler(3)
holder = Holder()
handlers = [Handler(1), Handler(2)]


def replace() -> int:
    global handler
    handler = Handler(50)
    return 1
