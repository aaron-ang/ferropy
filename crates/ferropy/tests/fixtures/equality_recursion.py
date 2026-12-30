class Once:
    def __init__(self) -> None:
        self.calls = 0

    def __eq__(self, other: object) -> bool:
        self.calls += 1
        return self.calls == 1


class Always:
    def __eq__(self, other: object) -> bool:
        return True


once = Once()
a: list[object] = [once]
b: list[object] = [Once()]
a.append(a)
b.append(b)
print(a == b, once.calls)
b.append(1)
once.calls = 0
try:
    print(a < b)
except TypeError:
    print("TypeError", once.calls)

c: list[object] = [Always()]
d: list[object] = [Always()]
c.append(c)
d.append(d)
for longer in range(2):
    try:
        print(c < d)
    except RuntimeError as error:
        print(repr(error)[:14])
    d.append(1)


class Growing:
    def __eq__(self, other: object) -> bool:
        x: list[object] = [Growing()]
        y: list[object] = [Growing()]
        ends[0].append(x)
        ends[1].append(y)
        ends[0] = x
        ends[1] = y
        return True


for ordered in range(2):
    e: list[object] = [Growing()]
    f: list[object] = [Growing()]
    ends = [e, f]
    try:
        print(e < f if ordered == 1 else e == f)
    except RuntimeError as error:
        print(repr(error)[:14])
