# Looks up, compares and formats every member of enums that hold each kind of
# value, by each kind of value.
from enum import Enum, auto, unique


@unique
class Numbered(Enum):
    ONE = auto()
    TWO = auto()
    THREE = auto()


class Aliased(Enum):
    ZERO = 0
    ONE = 1
    NOUGHT = 0
    UNO = 1
    TEXT = "1"


class Kinds(Enum):
    NONE = None
    TRUE = True
    FALSE = False
    HALF = 0.5
    INFINITE = 1e999
    LARGE = 9223372036854775807
    NEGATIVE = -7
    TEXT = "\u00e9\n"
    EMPTY = ""
    BYTES = b"a"
    UNIT = ()
    PAIR = (1, "a")
    NESTED = ((0.5, None), "b")


class Written(Enum):
    LOW = 1
    HIGH = 2

    def __str__(self) -> str:
        return self.name.lower()

    def __repr__(self) -> str:
        return "Written:" + str(self)

    def __bool__(self) -> bool:
        return self is Written.HIGH

    def __len__(self) -> int:
        return 9

    def __lt__(self, other: "Written") -> bool:
        return self.scale(1) < other.scale(1)

    def scale(self, by: int = 10) -> int:
        return self.value * by


class Equal(Enum):
    A = 1
    B = 2

    def __eq__(self, other: object) -> bool:
        return isinstance(other, Equal)

    def __hash__(self) -> int:
        return 5


class Formatted(Enum):
    A = "a"

    def __format__(self, format_spec: str) -> str:
        return f"<{format_spec}>"


# Its hash is the one of 1, and it equals every value.
class Matching:
    def __eq__(self, other: object) -> bool:
        return True

    def __hash__(self) -> int:
        return hash(1)

    def __repr__(self) -> str:
        return "Matching"


# Has methods that print and raise, depending on `kind`.
class Probe:
    def __init__(self, kind: int) -> None:
        self.kind = kind

    def __eq__(self, other: object) -> bool:
        # A dict can compare a key twice, depending on the hashes of strings.
        if self.kind != 0:
            print("eq", self.kind, other)
        if self.kind == 1:
            raise KeyError("eq")
        if self.kind == 2:
            raise TypeError("eq")
        if self.kind == 3:
            raise IndexError("eq")
        return other == "1"

    def __hash__(self) -> int:
        if self.kind == 4:
            raise KeyError("hash")
        if self.kind == 5:
            raise TypeError("hash")
        if self.kind == 6:
            raise IndexError("hash")
        return hash(1)

    def __repr__(self) -> str:
        return f"Probe({self.kind})"


class Unhashable:
    def __eq__(self, other: object) -> bool:
        print("eq", other)
        return other == "1"

    def __repr__(self) -> str:
        return "Unhashable"


def probed(value: object) -> str:
    try:
        return repr(Aliased(value))
    except (LookupError, TypeError, ValueError) as error:
        return f"{type(error).__name__} {error}"


def described(value: object) -> str:
    return f"{type(value)} {type(value).__name__} {isinstance(value, type)}"


def numbered(value: object) -> str:
    try:
        return repr(Numbered(value))
    except (TypeError, ValueError) as error:
        return f"{type(error).__name__} {error}"


def aliased(value: object) -> str:
    try:
        return repr(Aliased(value))
    except (TypeError, ValueError) as error:
        return f"{type(error).__name__} {error}"


def kinds(value: object) -> str:
    try:
        return repr(Kinds(value))
    except (TypeError, ValueError) as error:
        return f"{type(error).__name__} {error}"


def written(value: object) -> str:
    try:
        return repr(Written(value))
    except (TypeError, ValueError) as error:
        return f"{type(error).__name__} {error}"


def equal(value: object) -> str:
    try:
        return Equal(value).name
    except (TypeError, ValueError) as error:
        return f"{type(error).__name__} {error}"


def named(name: str) -> list[str]:
    found = []
    for index in range(4):
        try:
            if index == 0:
                found.append(str(Numbered[name]))
            elif index == 1:
                found.append(str(Aliased[name]))
            elif index == 2:
                found.append(str(Kinds[name]))
            else:
                found.append(str(Written[name]))
        except KeyError as error:
            found.append(f"KeyError {error}")
    return found


def formatted(member: object) -> list[str]:
    found = [str(member), repr(member), f"{member}", f"{member!r:>30}", f"{[member]}"]
    for spec in ("", ">20", "*^21", "<3", ".4", "d"):
        try:
            found.append(f"{member:{spec}}")
        except ValueError as error:
            found.append(type(error).__name__)
    return found


def compared(a: object, b: object) -> str:
    return f"{a == b} {a != b} {a in (b,)} {a in [b, 1]}"


def total() -> int:
    result = 0
    for member in Numbered:
        result += member.value
    for index, item in enumerate(Aliased):
        if item is not Aliased.TEXT:
            result += index
    return result


def kind_of(member: Aliased) -> str:
    if member is Aliased.NOUGHT:
        return "zero"
    if member is Aliased.ONE:
        return "one"
    return "text"


def scaled() -> list[int]:
    found = []
    for member in Written:
        found.append(member.scale())
        found.append(member.scale(by=3))
    return found


def contained(member: Numbered) -> str:
    return f"{member in Numbered} {member not in Numbered}"


def counted(members: dict[Numbered, int], member: Numbered) -> int:
    members[member] = members.get(member, 0) + member.value
    return members[member]


print(Numbered, len(Numbered), bool(Numbered), list(Numbered), list(reversed(Numbered)))
print(Aliased, len(Aliased), bool(Aliased), tuple(Aliased), [*reversed(Aliased)])
print(Kinds, len(Kinds), bool(Kinds), list(Kinds))
print(Written, len(Written), bool(Written), list(Written), sorted(Written))

everything: list[object] = [*Numbered, *Aliased, *Kinds, *Written, *Equal, *Formatted]
values: list[object] = [
    None,
    False,
    True,
    0,
    1,
    2,
    3,
    4,
    -7,
    10**30,
    2**63 - 1,
    2.0**63,
    -0.0,
    0.5,
    1.0,
    2.0,
    float("inf"),
    float("nan"),
    1 + 0j,
    "",
    "1",
    "\u00e9\n",
    "ONE",
    b"a",
    b"",
    (),
    (1, "a"),
    (True, "a"),
    (1, "b"),
    ((0.5, None), "b"),
    ([],),
    [],
    [1],
    {},
    {1},
    frozenset({1}),
    Matching(),
    Numbered,
    int,
]
for value in values + everything:
    print(numbered(value), aliased(value), kinds(value), written(value), equal(value), sep=" | ")
for kind in range(7):
    print(probed(Probe(kind)), probed((Probe(kind), 2)))
print(probed(Unhashable()), probed((Unhashable(), 2)))
print(described(Aliased), described(Aliased.ONE), described(int))
for name in ("ONE", "TWO", "NOUGHT", "ZERO", "TEXT", "LOW", "one", "", "name", "__class__"):
    print(named(name))
for member in everything:
    print(formatted(member), bool(member))
    for other in everything:
        print(compared(member, other), end=" ")
    print()

print(total(), scaled(), Written.LOW < Written.HIGH, len(Written.LOW))
for item in Aliased:
    print(item.name, item.value, kind_of(item))
counts: dict[Numbered, int] = {}
for number in Numbered:
    print(number.name, number.value, contained(number), counted(counts, number))
print(counted(counts, Numbered.TWO), counts, counts[Numbered.ONE])
first, *rest = Numbered
print(first, rest, Aliased.NOUGHT is Aliased.ZERO, Aliased.UNO.name)
