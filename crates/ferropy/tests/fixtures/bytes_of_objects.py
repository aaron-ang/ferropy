from collections.abc import Iterator


class Refusal(TypeError):
    pass


class Both(ValueError, TypeError):
    pass


class Count:
    def __init__(self, error: Exception | None) -> None:
        self.error = error

    def __index__(self) -> int:
        print("index")
        error = self.error
        if error is not None:
            raise error
        return 3


class Items(Count):
    def __iter__(self) -> Iterator[int]:
        print("iter")
        return iter([1, 2])


class Sequence(Count):
    def __getitem__(self, index: int) -> int:
        if index > 2:
            raise IndexError
        return index


class Broken(Items):
    def __iter__(self) -> Iterator[int]:
        raise Refusal("iter")


class Plain:
    def __iter__(self) -> Iterator[int]:
        return iter([4, 5])


class Counted(Plain):
    def __index__(self) -> int:
        return 3


def convert_plain(value: Plain) -> bytes:
    return bytes(value)


def convert(value: Count) -> None:
    try:
        print(bytes(value))
    except Refusal:
        print("Refusal")
    except TypeError:
        print("TypeError")
    except ValueError:
        print("ValueError")


def convert_union(value: Items | int) -> bytes:
    return bytes(value)


errors = [None, TypeError("a"), Refusal("b"), Both("c"), ValueError("d")]
for error in errors:
    convert(Count(error))
    convert(Items(error))
    convert(Sequence(error))
    convert(Broken(error))
print(bytes(Items(TypeError("e"))), bytes(Sequence(TypeError("f"))))
print(convert_union(Items(TypeError("g"))), convert_union(2))
print(convert_plain(Plain()), convert_plain(Counted()))
print(list(map(bytes, [Items(TypeError("h"))])))
