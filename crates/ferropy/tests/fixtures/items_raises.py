class Missing(Exception):
    pass


class Sparse:
    def __init__(self) -> None:
        self.cells: dict[int, int] = {}

    def __getitem__(self, key: int) -> int:
        if key not in self.cells:
            raise Missing("no cell")
        return self.cells[key]

    def __setitem__(self, key: int, value: int) -> None:
        print("store", key, value)
        self.cells[key] = value


def main() -> None:
    sparse = Sparse()
    try:
        print(sparse[3])
    except Missing:
        print("missing read")
    print(sparse.cells)
    sparse[3] += 1
    print("not reached")


main()
