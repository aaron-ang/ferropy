class Index:
    def __init__(self, value: int) -> None:
        self.value = value

    def __index__(self) -> int:
        print("index", self.value)
        return self.value


class Bag:
    def __init__(self) -> None:
        self.items = {0: 10, 1: 11, 2: 12}

    def __getitem__(self, key: int) -> int:
        print("get", key)
        return self.items[key]

    def __setitem__(self, key: int, value: int) -> None:
        print("set", key, value)
        self.items[key] = value

    def __delitem__(self, key: int) -> None:
        print("del", key)
        del self.items[key]


class Loud(Bag):
    def __getitem__(self, key: int) -> int:
        print("loud", key)
        return super().__getitem__(key) * 2


class Plain:
    pass


def say(n: int) -> int:
    print("say", n)
    return n


def first(x: str | list[str] | tuple[str, ...]) -> str:
    return x[0]


def last(x: bytes | list[int]) -> int:
    return x[-1]


def mixed(x: str | list[int]) -> str | int:
    return x[say(1)]


def pick(x: list[int] | dict[int, int] | Bag) -> list[int] | dict[int, int] | Bag:
    print("pick")
    return x


def update(x: list[int] | dict[int, int] | Bag) -> None:
    print(pick(x)[say(1)])
    pick(x)[say(0)] = say(5)
    x[1] += say(7)
    x[0], x[1] = x[1], x[0]
    for x[1] in [3, 4]:
        pass
    print(x[0], x[1])
    del pick(x)[say(1)]
    try:
        print(x[9])
    except KeyError:
        print("KeyError")
    except IndexError:
        print("IndexError")


def indexes(x: list[int] | tuple[int, ...], y: list[int] | dict[Index, int]) -> None:
    print(x[Index(1)])
    key = Index(0)
    y[key] = 1
    y[key] += 1
    print(y[key])
    del y[key]


def kinds(x: list[int | str] | dict[int, str]) -> None:
    item = x[0]
    if isinstance(item, str):
        print(item.upper())
    else:
        print(item + 1)
    x[0] = "stored"
    print(x[0])


def nested(x: dict[str, list[int] | dict[int, int]], bag: list[int] | Bag) -> None:
    x["a"][0] = 1
    x["a"][0] += bag[0]
    print(x["a"][0], x["a"])


class Names:
    def __getitem__(self, key: str) -> str:
        return key * 2

    def __del__(self) -> None:
        print("released")


def make(names: bool) -> dict[str, int] | Names:
    return Names() if names else {"a": 1}


def stores_a_bool(x: list[bool] | list[int]) -> int:
    x[0] = True
    return x[0]


def suppressed(x: str | list[int] | Plain, key: int) -> None:
    for step in range(2):
        try:
            if step == 0:
                x[key] = 1  # type: ignore
            else:
                del x[key]  # type: ignore
            print("done")
        except TypeError:
            print("TypeError")


print(first("ab"), first(["x"]), first(("y", "z")))
print(last(b"ab"), last([1, 2]))
print(mixed("ab"), mixed([1, 2]))
update([1, 2, 3])
update({0: 1, 1: 2})
update(Bag())
update(Loud())
indexes([1, 2], [5])
indexes((1, 2), {})
kinds([1, "a"])
kinds({0: "b"})
nested({"a": [0]}, [4])
nested({"a": {}}, Loud())
suppressed("ab", 0)
suppressed([1], 0)
suppressed(Plain(), 0)
print(make(False)["a"], stores_a_bool([1]), stores_a_bool([False]))
print(make(True)["a"])
