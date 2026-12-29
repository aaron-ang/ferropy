from typing import Literal


class Bag:
    def __init__(self, items: list[int]) -> None:
        self.items = items

    def __len__(self) -> int:
        print("len of Bag")
        return len(self.items)

    def __contains__(self, item: int) -> bool:
        print("contains", item)
        return item in self.items


class Flag:
    def __init__(self, on: bool) -> None:
        self.on = on

    def __bool__(self) -> bool:
        print("bool of Flag", self.on)
        return self.on


class Both(Flag):
    def __len__(self) -> int:
        print("len of Both")
        return 0


class Sized:
    def __len__(self) -> bool:
        return True


class Failure(ValueError):
    def __len__(self) -> int:
        return len(str(self))

    def __bool__(self) -> bool:
        return self.args == ()


class Counter:
    def __init__(self) -> None:
        self.calls = 0

    def __contains__(self, item: str) -> bool:
        self.calls += 1
        return item == "a"


def describe(value: int | Flag | None) -> str:
    if value:
        return "true"
    return "false"


def holds(bag: Bag) -> bool:
    return 2 in bag


def measure(sized: Bag) -> int:
    return len(sized)


class Toggle:
    def __init__(self, first: bool) -> None:
        self.on = first
        self.name = "t" if first else "f"

    def __bool__(self) -> bool:
        print("bool", self.name)
        self.on = not self.on
        return not self.on


class Always:
    def __bool__(self) -> Literal[True]:
        print("Always")
        return True


class Never:
    def __bool__(self) -> Literal[False]:
        print("Never")
        return False


class Base:
    def __len__(self) -> int:
        return 3


class Sub(Base):
    def __len__(self) -> int:
        return super().__len__() + 1


class Recorder:
    def __init__(self, log: list[int]) -> None:
        self.log = log

    def __bool__(self) -> bool:
        self.log.append(9)
        return True

    def __len__(self) -> int:
        self.log.append(7)
        return 1

    def __contains__(self, x: int) -> bool:
        self.log.append(x)
        return True


class Raiser:
    def __bool__(self) -> bool:
        raise ValueError("x")

    def __len__(self) -> int:
        raise KeyError("l")

    def __contains__(self, x: int) -> bool:
        raise IndexError("c")


def literals(a: Always, n: Never) -> int:
    if a:
        print("yes")
    if n:
        print("no")
    else:
        print("else")
    while n:
        print("never")
    x = 1 if a else 2
    if not n:
        return x
    return 5


def toggles(a: Toggle, b: Toggle) -> None:
    if a and b:
        print("ab")
    if b or a:
        print("ba")
    print(1 if a else 2, [0 for _ in range(1) if b])
    print(not a, not not b)


def order(xs: list[int], r: Recorder) -> None:
    print(xs[0], len(xs), 1 if r else 0, len(xs))
    print([len(xs), len(r), 5 in r, len(xs)])
    print(f"{len(xs)} {not r} {len(xs)}")


def unwind(x: Raiser, k: int) -> int:
    n = 0
    try:
        n = 1
        if k == 0 and x:
            n = 2
        if k == 1:
            n = len(x)
        if k == 2 and 1 in x:
            n = 4
        n = 9
    except ValueError:
        return n + 10
    except KeyError:
        return n + 20
    except IndexError:
        return n + 30
    return n


class Truthy:
    def __len__(self) -> int:
        return True


class Inherit(Truthy):
    pass


class Lens:
    def __init__(self, v: int) -> None:
        self.v = v

    def __len__(self) -> int:
        return self.v


def main() -> None:
    bag = Bag([1, 2])
    empty = Bag([])
    print(bool(bag), bool(empty), not bag, len(bag), len(empty))
    print(1 in bag, 5 in bag, 7 not in bag, holds(bag))
    print(bool(Flag(True)), bool(Flag(False)), bool(Both(True)), len(Both(False)))
    print(len(Sized()), bool(Sized()), not Sized())
    for item in [Flag(True), Flag(False)]:
        if item:
            print("on")
        elif not item:
            print("off")
    counter = Counter()
    print("a" in counter, "b" in counter, not ("a" in counter), counter.calls)
    print(describe(0), describe(2), describe(None), describe(Flag(False)), describe(Flag(True)))
    print(measure(bag), len(Sized()))
    flags = [Flag(False), Flag(True)]
    print([i for i in range(2) if flags[i]])
    print([i for i in range(2) if not flags[i] and i > 0])
    assert bag, "bag is empty"
    print(1 if bag else 2, 1 if empty else 2)
    while empty:
        print("never")
    total = 0
    for i in range(3):
        if bag and i in bag:
            total += i
    print(total)
    for flag in flags:
        match flag:
            case _ if flag:
                print("matched")
            case _:
                print("unmatched")
    maybe: Flag | None = None
    print(bool(maybe), maybe is None)
    maybe = Flag(True)
    print(bool(maybe))
    print(bool(Both(False)), bool(Failure("x")), bool(Failure()), len(Failure("ab")))
    print(bool(None), bool(), bool([]), bool(bag.items))
    print(literals(Always(), Never()))
    toggles(Toggle(True), Toggle(False))
    print(len(Sub()), bool(Sub()))
    log: list[int] = []
    order([1], Recorder(log))
    print(log)
    print([unwind(Raiser(), k) for k in range(4)])
    print(len(Truthy()), bool(Truthy()), len(Inherit()), bool(Inherit()))
    lens = Lens(2)
    lens.v = True
    print(len(lens), bool(lens), len(Lens(True)), bool(Lens(False)))


main()


class Flicker:
    def __init__(self, name: str) -> None:
        self.name = name
        self.tests = 0

    def __bool__(self) -> bool:
        self.tests += 1
        print("test", self.name, self.tests)
        return self.tests % 2 == 0


def branches_and_values(a: Flicker, b: Flicker, n: int) -> None:
    print(bool(a and b))
    print(bool(a or b))
    print(not (a and b))
    print(bool(a and n), not (n and b))
    print(bool(not (a and b)), not not (a or b))
    print(bool(0 or a), not (1 and a), bool(0 or a or b))
    print(bool((c := a) and c.tests), c.name, bool(None or a or "x"))
    if a and b:
        print("and")
    if not (a and b):
        print("not and")
    if not (n and not (a or b)):
        print("not or")
    if bool(a or b) and not (a and b):
        print("value in a branch")
    print("some" if not (a or b) else "none")
    print([i for i in range(3) if not (a and b)])


branches_and_values(Flicker("a"), Flicker("b"), 3)


class Certain:
    def __bool__(self) -> bool:
        return True


print(bool(0 or Certain()), not (0 or Certain()), not (1 and Certain()), bool(Certain() and Flicker("c")))
