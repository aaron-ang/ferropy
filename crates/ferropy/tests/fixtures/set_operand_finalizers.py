class Discard:
    def __init__(self, values: set[int], n: int) -> None:
        self.values = values
        self.n = n

    def __del__(self) -> None:
        self.values.discard(self.n)
        print("del", self.n)


def main() -> None:
    s = {1, 2}
    print(s.union({1: Discard(s, 1)}) == s, len(s))
    s = {1, 2, 3}
    print(len(s.difference({3: Discard(s, 1)})), len(s))
    s = {1, 2, 3}
    print(s.intersection({3: Discard(s, 2)}) == s, len(s))
    s = {1, 2, 3}
    print(s.update({4: Discard(s, 3)}), len(s))
    s = {1, 2, 3}
    s.difference_update({3: Discard(s, 1)})
    print(s)


main()
