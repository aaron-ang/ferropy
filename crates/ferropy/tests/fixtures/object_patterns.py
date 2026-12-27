class Command:
    LIMIT = 3

    def __init__(self, op: str, args: list[int], extra: int | None = None) -> None:
        self.op = op
        self.args = args
        self.extra = extra
        self.log: list[str] = []

    @property
    def last(self) -> int | None:
        self.log.append("last")
        return self.extra

    def grow(self) -> bool:
        self.extra = 100
        return True

    def guarded(self) -> str:
        match self.extra:
            case n if self.grow() and n is None:
                return f"none before {self.extra}"
            case n:
                return f"{n} before {self.extra}"

    def next(self) -> int:
        match self.extra:
            case None:
                return 0
            case _:
                return self.extra + 1


def name(command: Command) -> str:
    match command.op:
        case "add":
            return "adding"
        case "sub" | "minus":
            return "subtracting"
        case other:
            return "other " + other


def shape(command: Command) -> str:
    match command.args:
        case []:
            return "empty"
        case [x]:
            return f"one {x}"
        case [x, *rest]:
            return f"{x} and {rest}"
    return "?"


def size(command: Command) -> str:
    match command.extra:
        case None:
            return "none"
        case Command.LIMIT:
            return "limit"
        case n if n > command.LIMIT:
            return f"big {n}"
        case n:
            return f"small {n}"


commands = [
    Command("add", []),
    Command("minus", [1], 3),
    Command("mul", [1, 2, 3], 5),
    Command("x", [], 1),
]
for command in commands:
    print(name(command), shape(command), size(command), command.next(), command.guarded())
match commands[0].last:
    case 100 | 200 as k:
        print(k, commands[0].log)


def first(commands: list[Command]) -> str:
    match commands:
        case []:
            return ""
        case [one]:
            return one.op
        case [one, *rest]:
            return one.op + first(rest)
    return "?"


def named(commands: dict[str, Command]) -> str:
    match commands:
        case {"a": command, **rest}:
            return f"{command.op} {len(rest)}"
        case _:
            return "none"


def optional(command: Command | None) -> str:
    match command:
        case None:
            return "none"
        case found:
            return found.op


print(first(commands), named({"a": commands[1], "b": commands[2]}), named({}))
print(optional(None), optional(commands[0]))
match commands[1].op, commands[1].args:
    case "minus", [n]:
        print("both", n)
    case _:
        print("neither")
match commands[1]:
    case same:
        same.op = "changed"
print(commands[1].op)
