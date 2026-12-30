class A:
    def __call__(self, n: int) -> int:
        return n + 1


class Late:
    pass


def early(k: type[Late] | None = None) -> bool:
    return k is Late


class Undefined:
    pass


print(early(Late))
k = A
print(k()(3))
del k


class Count:
    n = 0

    @classmethod
    def bump(cls) -> int:
        return cls.n + 1


class Two(Count):
    pass


for c in (Two, Count, Two):
    print(c.bump(), c.n, Count.n)
while (c := Two) is not Count:
    print(c)
    break
r = [Count] * 2 + [Two]
print(r, r.index(Two), r.count(Count), Two in r)
z: tuple[type[Count], int] = (Two, 1)
q, w = z
print(q.bump(), w)


def ret(flag: bool) -> type[Count] | str:
    return Count if flag else "s"


v = ret(True)
if not isinstance(v, str):
    print(v.bump())
if isinstance(ret(False), str):
    print("str")
print(issubclass(type(Two()), Count), type(Two()) == Two, type(Two())().bump())
