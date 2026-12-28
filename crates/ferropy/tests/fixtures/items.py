class Missing(Exception):
    pass


class Grid:
    def __init__(self, cells: list[int]) -> None:
        self.cells = cells

    def __getitem__(self, key: int) -> int:
        print("get", key)
        return self.cells[key]

    def __setitem__(self, key: int, value: int) -> None:
        print("set", key, value)
        self.cells[key] = value

    def __delitem__(self, key: int) -> None:
        print("del", key)
        del self.cells[key]


class Keys:
    def __getitem__(self, key: object) -> str:
        print("keys", key)
        return "ok"


class Sparse:
    def __init__(self) -> None:
        self.cells: dict[int, int] = {1: 1}

    def __getitem__(self, key: int) -> int:
        if key not in self.cells:
            raise Missing("no cell")
        return self.cells[key]

    def __setitem__(self, key: int, value: int) -> None:
        print("store", key, value)
        self.cells[key] = value


class Loud(Grid):
    def __getitem__(self, key: int) -> int:
        print("loud get", key)
        return super().__getitem__(key) * 10

    def __setitem__(self, key: int, value: int) -> None:
        super().__setitem__(key, value + 1)


class Flags:
    def __getitem__(self, key: int) -> int:
        return key > 0


current = Grid([7, 8])


class Swap:
    def __getitem__(self, key: int) -> int:
        global current
        old = current.cells[0]
        current = Grid([key, key])
        return old


def pick(name: str, value: int) -> int:
    print("eval", name)
    return value


def grid_of(name: str, grid: Grid) -> Grid:
    print("eval", name)
    return grid


def bump(sparse: Sparse, key: int) -> None:
    try:
        sparse[key] += 1
    except Missing:
        print("missing", key)


def show_pairs(grids: dict[str, Grid]) -> None:
    for name, grid in grids.items():
        print(name, grid[0])


def main() -> None:
    show_pairs({"one": Grid([7, 8])})
    grid = Grid([1, 2, 3])
    print(grid[-1], grid[0] + grid[0])
    print(Keys()[1, 2], Keys()[True])
    grid_of("container", grid)[pick("key", 1)] = pick("value", 9)
    grid[pick("k", 2)] += pick("v", 10)
    print(grid.cells)
    del grid[pick("a", 0)], grid[pick("b", 1)]
    print(grid.cells)
    sparse = Sparse()
    bump(sparse, 1)
    bump(sparse, 2)
    print(sparse.cells)
    loud = Loud([4, 5])
    print(loud[1])
    loud[0] += 1
    print(loud.cells)
    print(Flags()[1] + 1, Flags()[-1])
    print(Swap()[5], current.cells)
    fresh = Grid([1, 2, 3])
    for fresh[0] in [5, 6]:
        print("loop", fresh.cells)
    fresh[1], fresh[2] = fresh[2], fresh[1]
    print(fresh.cells)


main()
