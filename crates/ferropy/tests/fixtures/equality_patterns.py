from collections.abc import Callable, Iterator


class Code(Exception):
    def __init__(self, number: int) -> None:
        super().__init__(number)
        self.number = number

    def __eq__(self, other: object) -> bool:
        print("eq", self.number, other)
        return isinstance(other, Code) and self.number == other.number

    def __hash__(self) -> int:
        print("hash", self.number)
        return self.number % 2

    def __str__(self) -> str:
        return f"<{self.number}>"


class Box:
    LIMIT = 1

    def __init__(self, held: object) -> None:
        self.held = held

    def __eq__(self, other: object) -> bool:
        print("compare", self, other)
        return isinstance(other, Box) and self.held == other.held

    def __hash__(self) -> int:
        return 1

    def __str__(self) -> str:
        return f"[{self.held}]"


class Wild:
    def __init__(self, accepts: str) -> None:
        self.accepts = accepts

    def __eq__(self, other: object) -> bool:
        print("asked for", other)
        if other == "raise":
            raise ValueError("compared")
        return other == self.accepts


def attribute(box: Box) -> str:
    match box:
        case Box(held=1):
            return "one"
        case Box(held="a" | "b"):
            return "text"
        case Box(held=None):
            return "none"
        case Box(held=Box(held=2)):
            return "nested"
        case Box(held=Code(number=3) as code):
            return f"code {code}"
    return "other"


for held in [1, "b", None, Box(2), Box(4), Code(3), Code(1), Wild("b")]:
    print(attribute(Box(held)))


def value(subject: object) -> str:
    match subject:
        case Box.LIMIT:
            return "limit"
        case "text":
            return "text"
        case "raise":
            return "raised"
        case Box(held=held):
            return f"box of {held}"
        case ["a", *rest] if rest == [Box(1)]:
            return "list"
    return "other"


for subject in [1, "text", Box(3), Wild("text"), [Wild("a"), Box(1)], Code(1)]:
    print(value(subject))
try:
    print(value(Wild("none")))
except ValueError as error:
    print(error)


def same(a: Box, b: Box) -> bool:
    return a == b


def show(shown: object) -> str:
    return f"{shown} {shown!s}"


def digest(code: Code) -> int:
    return hash(code)


compare: Callable[[Box, Box], bool] = same
print(compare(Box(1), Box(1)))
texts: list[Callable[[object], str]] = [show, lambda shown: str(shown)]
print([text(Code(8)) for text in texts])
hashes: Callable[[Code], int] = digest
print(hashes(Code(7)))


def codes(count: int) -> Iterator[Code]:
    for number in range(count):
        yield Code(number)


def repeated(count: int) -> Iterator[Box]:
    last = Box(0)
    for number in range(count):
        box = Box(number // 2)
        if box == last:
            yield box
        last = box


equal = (Box(number) == Box(1) for number in range(3))
for result in equal:
    print(result)
known = (code for code in codes(4) if code in {Code(2), Code(3)})
for code in known:
    print(code)
described = (str(code) + str(hash(code)) for code in codes(2))
for text in described:
    print(text)
for box in repeated(4):
    print(f"{box}")
