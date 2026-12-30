from collections.abc import Generator


class Mine(Exception):
    pass


class Other(Mine):
    pass


def gen() -> Generator[int, None, str]:
    try:
        yield 1
    except Mine as error:
        print("caught", type(error).__name__)
        yield 2
    return "done"


def run(cls: type[Mine]) -> None:
    g = gen()
    print(next(g))
    print(g.throw(cls))
    try:
        next(g)
    except StopIteration as stop:
        value: str = stop.value
        print(value)


run(Mine)
run(Other)


def classes() -> Generator[type[Mine], type[Mine], type[Mine]]:
    got = yield Mine
    print(got.__name__)
    return got


c = classes()
print(next(c).__name__)
try:
    c.send(Other)
except StopIteration as stop:
    last: type[Mine] = stop.value
    print(last is Other)


def outer() -> Generator[type[Mine], type[Mine], None]:
    result = yield from classes()
    print("result", result.__name__, isinstance(result(), Mine))


o = outer()
next(o)
try:
    o.send(Other)
except StopIteration:
    print("end")
