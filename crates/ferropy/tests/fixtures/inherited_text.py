class Base:
    def __init__(self) -> None:
        self.name = "b"

    def __str__(self) -> str:
        return "base " + self.name


class Mix:
    def __repr__(self) -> str:
        return "mix"


class Both(Base, Mix):
    pass


class Deep(Both):
    def __str__(self) -> str:
        return super().__str__() + repr(self) + super().__repr__()

    def __repr__(self) -> str:
        return "deep/" + super().__repr__()


class Bare:
    def __str__(self) -> str:
        return super().__str__()[:15]

    def again(self) -> str:
        return self.__str__() + str(self)


def show(b: Base, m: Mix) -> None:
    print(b, m, str(b), repr(m), m.__str__(), Mix.__str__(m), Base.__str__(b))


class Kid(Bare):
    def __repr__(self) -> str:
        return "a kid with a long name"


show(Both(), Both())
show(Deep(), Deep())
show(Base(), Mix())
print(Bare(), Bare().again(), Kid(), Kid().again(), Bare.__str__(Kid()))
x: Base | int | None = Deep()
print(x, f"{x}", [x])
b: list[Base | Mix] = [Deep(), Mix()]
print(b, *b)
for v in b:
    print(v, str(v), repr(v))
print("é", repr("é"), f"{Mix()=}", f"{Mix()=!s}")
t = (Mix(),)
print(t, str(t), repr(t), f"{t}", f"{t!a}", f"{t!r:>10}", f"{[t]=}")
