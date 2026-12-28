from typing import Self


class Version:
    def __init__(self, n: int) -> None:
        self.n = n

    def __lt__(self, other: Self) -> bool:
        return self.n < other.n

    def __add__(self, other: Self) -> Self:
        self.n += other.n
        return self

    def __neg__(self) -> Self:
        return self

    def both(self, other: Self) -> bool:
        return self < other


class Other:
    def run(self, a: Version, b: Version) -> bool:
        return a < b


def main() -> None:
    a, b = Version(1), Version(2)
    print(a < b, (a + b).n, (-a).n, Other().run(a, b), a.both(b))


main()
