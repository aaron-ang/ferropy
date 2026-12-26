class Base:
    made = 0

    def __init__(self, name: str) -> None:
        self.name = name
        Base.made += 1

    @property
    def size(self) -> int:
        return len(self.name)

    @size.setter
    def size(self, value: int) -> None:
        self.name = "x" * value

    @staticmethod
    def label() -> str:
        return "base"

    def kind(self) -> str:
        return "Base:" + self.label()


class Log(Base):
    level = 1

    def __init__(self, name: str) -> None:
        super().__init__(name)
        self.lines: list[str] = []

    def note(self, line: str) -> None:
        self.lines.append(line)

    def kind(self) -> str:
        return "Log>" + super().kind()

    @staticmethod
    def label() -> str:
        return "log"


def describe(b: Base) -> str:
    return b.kind() + b.name


def log(l: Log) -> int:
    l.note("n")
    return len(l.lines)


class Tagged:
    key = "tagged"


class First(Base, Tagged):
    key = "first"


class Second(Base, Tagged):
    pass


class Factory:
    def make(self) -> Base:
        return Base("made")
