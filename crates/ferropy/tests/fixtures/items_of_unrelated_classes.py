class A:
    def name(self) -> str:
        return 'a'


class B:
    def name(self) -> str:
        return 'b'


class X:
    def __getitem__(self, key: int) -> A:
        return A()


class Y:
    def __getitem__(self, key: int) -> B:
        return B()


def read(x: X | Y) -> A | B:
    return x[0]


def mixed(x: X | list[B]) -> A | B:
    return x[0]


def lists(x: list[A] | list[B]) -> A | B:
    return x[0]


def dicts(x: list[A] | dict[int, B] | Y) -> str:
    return x[0].name()


for x in (X(), Y()):
    print(read(x).name())
print(mixed(X()).name(), mixed([B()]).name())
print(lists([A()]).name(), lists([B()]).name())
print(dicts([A()]), dicts({0: B()}), dicts(Y()))
