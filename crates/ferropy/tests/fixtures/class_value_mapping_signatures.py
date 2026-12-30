from collections.abc import Callable


class Needs:
    def keys(self, required: int) -> list[str]:
        print("keys")
        return []


class Number:
    def keys(self) -> int:
        print("number")
        return 1


class Rest:
    def keys(self, *args: int, **named: int) -> list[str]:
        print(args, named)
        return ["a", "b"]

    def __getitem__(self, key: str) -> int:
        return len(key)


class Only:
    def keys(self, *, n: int = 2) -> list[str]:
        return ["a"] * n

    def __getitem__(self, key: str) -> int:
        return 7


class NoItems:
    def keys(self) -> list[str]:
        print("no items")
        return ["a"]


def held(make: Callable[..., object], source: object) -> None:
    try:
        print(make(source))
    except TypeError:
        print("TypeError")


sources: list[object] = [Needs(), Number(), Rest(), Only(), NoItems()]
for source in sources:
    held(dict, source)
make = dict
print(make())
