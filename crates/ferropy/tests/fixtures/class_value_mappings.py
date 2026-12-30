from collections.abc import Callable, Iterator


class Keys:
    def __init__(self, names: list[str]) -> None:
        self.names = names

    def keys(self) -> list[str]:
        print("keys")
        return self.names

    def __getitem__(self, key: str) -> int:
        if key == "bad":
            raise KeyError(key)
        return len(key)


class Longer(Keys):
    def __getitem__(self, key: str) -> int:
        return 10 + super().__getitem__(key)


class Other:
    def keys(self) -> Iterator[int]:
        yield 1
        yield 2

    def __getitem__(self, key: int) -> str:
        return str(key)


class Pairs:
    def __iter__(self) -> Iterator[tuple[str, int]]:
        yield ("p", 1)


def held(k: Callable[..., object], source: object, **named: int) -> None:
    try:
        print(k(source, **named))
    except (TypeError, KeyError, ValueError) as error:
        print(type(error).__name__)


for source in (Keys(["a", "bc"]), Longer(["a"]), Other(), Pairs(), Keys(["a", "bad"]), {"d": 1}, [("l", 2)], 3, [1], ["abc"]):
    held(dict, source)
held(type({}), Keys(["x"]), y=2)
make: Callable[[Keys], dict[str, int]] = dict
print(make(Longer(["q"])))
print([len(d) for d in map(dict, [Keys(["m"]), Keys([])])])
