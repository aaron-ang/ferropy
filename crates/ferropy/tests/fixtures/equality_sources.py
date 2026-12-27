class Clearing:
    """Its first comparison can clear the set or dict that is being read, and
    its second one fails, so the order of the elements does not matter."""

    def __init__(self, value: int) -> None:
        self.value = value

    def __eq__(self, other: object) -> bool:
        calls[0] += 1
        if calls[0] == 2:
            raise ValueError
        if clears[0]:
            left.clear()
            while keys:
                del names[keys.pop()]
        return True

    def __hash__(self) -> int:
        return self.value


calls = [0]
clears = [False]
left: set[Clearing] = set()
names: dict[Clearing, int] = {}
keys: list[Clearing] = []


def attempt(step: int, clearing: bool) -> None:
    clears[0] = clearing
    left.clear()
    left.update([Clearing(1), Clearing(2)])
    while keys:
        del names[keys.pop()]
    for value in range(1, 3):
        key = Clearing(value)
        keys.append(key)
        names[key] = value
    right = {Clearing(1), Clearing(2)}
    calls[0] = 0
    try:
        if step == 0:
            print(left == right)
        elif step == 1:
            print(left <= right)
        elif step == 2:
            print([left] == [right])
        elif step == 3:
            print(len(left - right))
        elif step == 4:
            right.update(left)
            print(len(right))
        elif step == 5:
            right -= left
            print(len(right))
        elif step == 6:
            right ^= left
            print(len(right))
        elif step == 7:
            print(len(left ^ right))
        elif step == 8:
            right.symmetric_difference_update(names)
            print(len(right))
        else:
            right.update(names)
            print(len(right))
    except ValueError:
        print("ValueError")
    print(step, calls[0], len(left), len(names))


for step in range(10):
    attempt(step, False)
    attempt(step, True)


class Updating:
    def __init__(self, action: int) -> None:
        self.action = action

    def __eq__(self, other: object) -> bool:
        if self.action == 1:
            source[2] = 99
        elif self.action == 2:
            source[4] = 40
        return True

    def __hash__(self) -> int:
        return 1


source: dict[object, int] = {Updating(0): 10, 2: 20, 3: 30}
for action in range(3):
    try:
        print([value for _, value in {Updating(action): 0, **source}.items()])
    except RuntimeError:
        print("RuntimeError")
