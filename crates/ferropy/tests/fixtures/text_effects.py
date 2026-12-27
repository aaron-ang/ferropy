

class T:
    count = 0

    def __init__(self, n: int) -> None:
        self.n = n
        self.seen: str | None = None

    def __repr__(self) -> str:
        T.count += 1
        self.seen = "yes"
        self.n += 1
        return "T" + "!" * self.n

    def __del__(self) -> None:
        print("del", self)


def f(t: T) -> str:
    return f"{t.n} {t} {t.n} {t!r:>8}|{t!s:<6}|{t=}"


t = T(1)
print(f(t), T.count, t.n)
print(t.n, t, t.n)
t.seen = None
print(t)
print(t.seen)
print(T.count, str(t), T.count, repr(t), T.count)
del t


def g() -> None:
    b = [T(1)]
    print(b, end="")
    print()
    print(*b, 3, sep=":")


g()
assert True, "x"
w = [1, 2]


class U:
    def __str__(self) -> str:
        w.append(3)
        return f"U{w}"


print(w, U(), w, f"{w} {U()} {w}", str(w) + str(U()) + str(w))
