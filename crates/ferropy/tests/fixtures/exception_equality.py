class Code(Exception):
    def __init__(self, code: int) -> None:
        super().__init__(code)
        self.number = code

    def __eq__(self, other: object) -> bool:
        print("eq", self.number)
        if not isinstance(other, Code):
            return NotImplemented
        return self.number == other.number

    def __hash__(self) -> int:
        print("hash", self.number)
        return self.number % 2

    def __repr__(self) -> str:
        return f"<{self.number}>"


class Sub(Code):
    pass


class Mixin:
    def __init__(self, tag: str) -> None:
        self.tag = tag

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Mixin) and self.tag == other.tag

    def __hash__(self) -> int:
        return len(self.tag)


class Mixed(Mixin, ValueError):
    pass


class Unhashed(Exception):
    def __eq__(self, other: object) -> bool:
        return True


print(Code(1) == Code(1), Code(1) == Code(3), Code(1) != Sub(1), Code(1) == 1, 1 == Code(1))
names = {Code(1): "a", Code(3): "b"}
print(names[Sub(3)], Code(2) in names, names)
print(len({Code(5), Code(5), Sub(7)}))
print(Mixed("a") == Mixed("a"), Mixed("a") == Mixin("a"), {Mixed("a"): 1}[Mixed("a")])
try:
    print(names[Code(9)])
except KeyError as e:
    print(e, repr(e))
unhashed: list[object] = [Unhashed(), 1]
try:
    print({unhashed[0]: 1})
except TypeError:
    print("unhashable")
try:
    raise Sub(4)
except Code as e:
    print(e == Code(4), hash(e), e in [Code(4)], e in {Code(4)})
    caught: BaseException = e
    print(caught == Code(4), hash(caught) == hash(Code(6)))
