def integer(value: int) -> bool:
    return not not value


def number(value: int | float | complex) -> bool:
    return not not value


def text(value: str) -> bool:
    return not not value


def sequence(value: list[int]) -> bool:
    return not not value


def mapping(value: dict[str, int]) -> bool:
    return not not value


def pair(value: tuple[int, ...]) -> bool:
    return not not value


def optional(value: str | None) -> bool:
    return not not value


def tagged(value: int | str | None) -> bool:
    return not not value


print(not None, not not None)
print(integer(0), integer(1208925819614629174706176), integer(True))
for value in [0, 1, 0.0, -0.0, 2.5, 0j, 2j, 1e309 - 1e309]:
    print(number(value))
print(text(""), text("rust"))
print(sequence([]), sequence([1]))
print(mapping({}), mapping({"value": 1}))
print(pair(()), pair((0, 0)))
print(optional(None), optional(""), optional("python"))
print(tagged(None), tagged(0), tagged(1), tagged(""), tagged("native"))


def mark(value: list[int]) -> list[int]:
    value.append(1)
    return value


def short_circuit(value: list[int], events: list[int]) -> None:
    if value and mark(events):
        print("and")
    if value or mark(events):
        print("or")
    print(not (value and mark(events)), events)


short_circuit([], [])
short_circuit([1], [])
