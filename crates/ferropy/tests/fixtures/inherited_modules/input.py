import storage
from storage import Base, Factory, First, Log, Second


class Json:
    tag = "json"

    def dump(self) -> str:
        return "{" + self.body() + "}"

    def body(self) -> str:
        return "?"


class User(Log, Json, Base):
    __slots__ = ("z",)

    def __init__(self, name: str) -> None:
        super().__init__(name)
        self.z = 3

    def body(self) -> str:
        self.note("body")
        return self.name + self.tag

    @classmethod
    def make(cls, name: str) -> "User":
        return cls(name)


class Admin(User):
    def body(self) -> str:
        return super().body() + "!"


for u in [User("u"), User.make("m"), Admin.make("a"), Admin("b")]:
    print(u.dump(), u.lines, u.size, u.z, u.kind(), storage.describe(u), storage.log(u))
    u.size = 9
    print(u.size, u.name)
    del u.name
print(User.made, Admin.made, Log.level, User.level)
items: list[Base] = [User("q"), Base("r"), Admin("s")]
print([b.kind() for b in items])
e = {items[0]: 1}
print(e[items[0]], items[0] == items[0], items[0] == items[1])


class FirstFactory(Factory):
    def make(self) -> First:
        return First("first")


class SecondFactory(Factory):
    def make(self) -> Second:
        return Second("second")


def made(factory: Factory) -> str:
    return factory.make().kind() + factory.make().name


print(made(Factory()), made(FirstFactory()), made(SecondFactory()))
