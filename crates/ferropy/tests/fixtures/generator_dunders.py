from collections.abc import Iterator


class Vec:
    def __init__(self, n: int) -> None:
        self.n = n

    def __add__(self, other: int) -> Iterator[int]:
        yield self.n + other

    def __getitem__(self, key: int) -> Iterator[int]:
        return iter([key, self.n])

    def __call__(self) -> Iterator[int]:
        yield self.n

    def __neg__(self) -> Iterator[int]:
        yield -self.n

    def __enter__(self) -> Iterator[int]:
        return iter([self.n])

    def __exit__(self, *args: object) -> None:
        print("exit")



v = Vec(3)
print(list(v + 1), list(v[7]), list(v()), list(-v))
with v as it:
    print(next(it))
added = v
print(list(added + 2))
