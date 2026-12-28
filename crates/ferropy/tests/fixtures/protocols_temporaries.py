class A:
    def __init__(self, n: int) -> None:
        self.n = n

    def __index__(self) -> int:
        return self.n

    def __contains__(self, k: int) -> bool:
        return k == self.n

    def __getitem__(self, k: int) -> int:
        return k + self.n

    def __setitem__(self, k: int, v: int) -> None:
        self.n = v

    def __delitem__(self, k: int) -> None:
        self.n = 0

    def __len__(self) -> int:
        return self.n

    def __bool__(self) -> bool:
        return self.n > 1

    def __format__(self, s: str) -> str:
        return s + str(self.n)

    def __float__(self) -> float:
        return 2.5

    def __int__(self) -> int:
        return 7

    def __round__(self, n: int = 0) -> int:
        return n

    def __lt__(self, o: "A") -> bool:
        return self.n < o.n

    def __neg__(self) -> int:
        return -self.n


class B(A):
    pass


# The code of a constructor call has a narrower class than ty gives it, because
# the class has a subclass.
def main() -> None:
    xs = [1, 2, 3, 4]
    print(1 in A(1), 1 in B(2), 1 not in A(1), A(1)[2], B(1)[2])
    print(1 in A(1) == 1, 0 < 1 not in A(2) != 1, 2 in B(2) in [2])
    A(1)[2] = 3
    A(1)[2] += 3
    del A(1)[2]
    print(len(A(3)), bool(A(3)), not A(1), len(B(2)), 1 if A(2) else 0)
    print(f"{A(1)} {A(2):x} {B(2):y}", format(A(1), "z"), format(B(1)))
    print(int(A(1)), float(A(1)), round(A(1)), round(A(1), 3), round(A(1), None), complex(A(1)), complex(A(1), B(2)))
    print(xs[A(1)], xs[A(1):A(3)], xs[:B(2)], xs[A(0):A(4):A(2)])
    xs[A(0)] = 9
    xs[A(0)] += 9
    xs[A(0):A(1)] = [5]
    del xs[A(0)]
    print(xs, [1] * A(2), A(2) * [1], "a" * B(2), A(1) < A(2), A(1) < B(2), -A(1))
    xs *= A(2)
    print(xs, xs.pop(A(0)), xs.index(4, A(0), A(4)), xs.index(4, 0, A(4)))
    for i in range(A(1), A(3)):
        print(i)
    b = b"abcabc"
    print(b.find(b"a", A(1), A(4)), b.find(A(97)), A(97) in b, bytes(A(2)), bytes([A(2)]), b[A(1)], b[A(1):], "abc"[A(1)], "abc"[A(1):A(2)])
    print(int("11", A(2)), round(2.345, A(1)))
    ys = [[1]]
    ys[A(0)][A(0)] += 1
    print(ys)


main()
