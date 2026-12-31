from collections.abc import Generator


def averager() -> Generator[float, float, str]:
    total = 0.0
    count = 0
    average = 0.0
    while count < 3:
        value = yield average
        total += value
        count += 1
        average = total / count
    return f"{count} values"


def echo() -> Generator[int, int | None, int]:
    got = 0
    while True:
        try:
            x = yield got
        except ValueError as error:
            print("caught", error)
            got = -1
            continue
        if x is None:
            return got
        got = x


def outer(log: list[str]) -> Generator[int, int | None, str]:
    first = yield from echo()
    log.append(f"first {first}")
    second = yield from echo()
    return f"{first} {second}"


a = averager()
print(next(a), a.send(10.0), a.send(20.0))
try:
    a.send(3.0)
except StopIteration as stop:
    text: str = stop.value
    print(text, stop.args, str(stop), repr(stop))
try:
    a.send(3.0)
except StopIteration as stop:
    empty: str | None = stop.value
    print(empty, stop.args)

e = echo()
try:
    e.send(4)
except TypeError:
    print("TypeError")
print(e.send(None), e.send(4), e.throw(ValueError("x")), e.throw(ValueError), e.send(9))
try:
    e.throw(KeyError("k"))
except KeyError as error:
    print("out", error)
try:
    e.throw(KeyError("k2"))
except KeyError as error:
    print("out", error)
print(e.close())

log: list[str] = []
o = outer(log)
print(next(o), o.send(5), o.throw(ValueError("y")), o.send(None), log, o.send(7))
try:
    next(o)
except StopIteration as stop:
    both: str = stop.value
    print(both)


def closer() -> Generator[int, None, int]:
    try:
        yield 1
    except GeneratorExit:
        return 5
    return 6


c = closer()
next(c)
print(c.close(), c.close())


def ignores() -> Generator[int]:
    while True:
        try:
            yield 1
        except GeneratorExit:
            pass
        else:
            return


g = ignores()
next(g)
try:
    g.close()
except RuntimeError:
    print("RuntimeError")
for item in g:
    print("item", item)


def finals() -> Generator[int, None, str]:
    try:
        return "early"
    finally:
        yield 3


f = finals()
print(next(f))
try:
    next(f)
except StopIteration as stop:
    early: object = stop.value
    if isinstance(early, str):
        print(early)


def raises_stop() -> Generator[int]:
    try:
        yield 1
    except StopIteration:
        print("saw")
        raise


r = raises_stop()
next(r)
try:
    r.throw(StopIteration("a"))
except RuntimeError as error:
    print("RuntimeError", error.__cause__ is None)

# Python 3.11 replaces a `StopIteration` thrown before the start as well.
fresh = raises_stop()
for _ in range(2):
    try:
        fresh.throw(StopIteration("b"))
    except StopIteration as stop:
        print("StopIteration", stop.args)
    except RuntimeError as error:
        print("RuntimeError", error, repr(error.__cause__))
expression: Generator[int] = (n for n in range(3))
try:
    expression.throw(StopIteration("c"))
except StopIteration as stop:
    print("StopIteration", stop.args)
except RuntimeError as error:
    print("RuntimeError", error, repr(error.__cause__))


def bare() -> Generator[None, str]:
    while True:
        line = yield
        print("line", line)


b = bare()
next(b)
b.send("one")
b.send("two")
b.close()
gen = (n * n for n in range(4))
print(next(gen), gen.send(None))
gen.close()
for item in gen:
    print("left", item)
gen2 = (n * n for n in range(4))
next(gen2)
try:
    gen2.throw(OSError("bad"))
except OSError as error:
    print(error)
print(next(gen2, -5))


class Sent:
    def __del__(self) -> None:
        print("dropped")


def resumes() -> Generator[int, Sent | None, None]:
    yield 1
    print("resumed")
    yield 2


kept = resumes()
print(next(kept))
print(kept.send(Sent()))
