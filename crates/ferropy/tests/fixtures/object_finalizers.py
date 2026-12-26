class D:
    def __init__(self, n: str) -> None:
        self.n = n

    def __del__(self) -> None:
        print("del", self.n)


def local() -> None:
    a = D("a")
    a = D("b")
    print("in local")
    del a
    print("after del")


def cond(flag: bool) -> None:
    x = D("x")
    if flag:
        del x
        print("deleted")
    else:
        print(x.n)
    print("end cond")


def loop() -> None:
    for i in range(2):
        d = D(str(i))
        print("body", d.n)
        del d
        print("tail")


def ret() -> D:
    d = D("ret")
    return d


def swap() -> None:
    a = D("s1")
    b = D("s2")
    a, b = b, a
    del b
    print("one left", a.n)
    del a


def take(d: D) -> None:
    print("take", d.n)
    del d
    print("released")


local()
cond(True)
cond(False)
loop()
r = ret()
print("got", r.n)
r = ret()
print("again")
del r
swap()
take(D("arg"))
k = D("keep")
take(k)
del k
print("list")
xs = [D("l0"), D("l1"), D("l2")]
xs[0] = D("new")
print("set item")
xs.pop()
print("popped")
del xs[0]
print("del item")
xs = [D("z")]
print("rebound")
del xs
print("done")
D("temp")
print("after temp")


# The last read of a variable passes its object on, but keeps it alive.
def replaced() -> None:
    a = D("first")
    take(a)
    print("taken")
    a = D("second")
    print("replaced")
    b = a
    print("shared", b.n)
    a = D("third")
    print("kept")
    b = a
    print("both")


replaced()
print("returned")
