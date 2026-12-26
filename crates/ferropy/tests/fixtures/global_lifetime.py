import weakref


class Resource:
    def __del__(self) -> None:
        print("released")


x = Resource()


def read() -> object:
    return x


reference = weakref.ref(x)
read()
x = None
print("after rebind", reference() is None)

x = Resource()
reference = weakref.ref(x)
read()
del x
print("after deletion", reference() is None)


cache: list[int] | None = None


def load() -> list[int]:
    global cache
    if cache is None:
        print("loading")
        cache = [1, 2]
    return cache


load().append(3)
print(load())
