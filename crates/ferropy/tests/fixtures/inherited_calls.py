class A:
    def go(self, n: int) -> int:
        return n

    def many(self, a: int, b: int = 2, *, c: int = 3) -> str:
        return f"A {a} {b} {c}"


class B(A):
    def go(self, n: int) -> int:
        return super().go(n) + 1

    def many(self, a: int, b: int = 20, *, c: int = 30) -> str:
        return f"B {a} {b} {c}"


def note(text: str) -> int:
    print(text)
    return len(text)


def use(a: A) -> None:
    print(a.many(note("one"), c=note("three")), a.many(1), a.many(1, note("xx")), a.many(b=note("b"), a=note("aa")))


def maybe(a: A | None) -> int:
    if a is not None:
        return a.go(1)
    return 0


use(A())
use(B())
print(maybe(None), maybe(A()), maybe(B()))
items: dict[str, list[A]] = {"x": [A(), B()], "y": []}
for key, group in items.items():
    print(key, [a.go(10) for a in group])
pair: tuple[A, B] = (B(), B())
print(pair[0].go(5), pair[1].go(6))
first, second = pair
print(first.go(7), second.go(8))
