from collections.abc import Iterator


class A:
    name = "A"

    @classmethod
    def deleted(cls, other: "type[A]") -> str:
        first = cls.name
        del cls
        cls = other
        return first + cls.name

    @classmethod
    def walrus(cls, other: "type[A]") -> list[str]:
        if (cls := other).name == "B":
            return [cls.name]
        return [cls.name, "x"]

    @classmethod
    def lazy(cls, others: "list[type[A]]") -> Iterator[str]:
        yield cls.name
        for cls in others:
            yield cls.name
        yield cls.name

    @classmethod
    def handled(cls) -> str:
        try:
            cls = int("x")
        except ValueError as cls:
            return type(cls).__name__
        return "none"

    @classmethod
    def number(cls, flag: bool) -> str:
        if flag:
            cls = 3
        return str(cls == 3)

    @classmethod
    def cond(cls, other: "type[A]", flag: bool) -> str:
        if flag:
            cls = other
        return cls.name

    @classmethod
    def after(cls, other: "type[A]") -> list[str]:
        first = cls.name
        cls = other
        return [first, cls.name, type(cls()).__name__]

    @classmethod
    def loop(cls, others: "list[type[A]]") -> list[str]:
        names = [cls.name]
        for cls in others:
            names.append(cls().name)
        return names + [cls.name]


class B(A):
    name = "B"


print(A.deleted(B), A.walrus(B), B.walrus(A), list(A.lazy([B, A, B])), list(B.lazy([])))
print(A.handled(), A.number(True), B.number(False))
print(A.cond(B, True), A.cond(B, False), B.cond(A, False))
print(A.after(B), B.after(A))
print(A.loop([B]), B.loop([]))
