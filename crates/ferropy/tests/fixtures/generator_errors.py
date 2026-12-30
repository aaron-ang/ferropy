from collections.abc import Generator


def swallow() -> Generator[int]:
    n = 0
    while True:
        n += 1
        try:
            yield n
        except (ValueError, KeyError) as error:
            print("swallowed", repr(error), error.args)
        except Exception:
            print("other")
            raise


s = swallow()
print(next(s), s.throw(ValueError("a", 1)), s.throw(KeyError), next(s))
try:
    s.throw(OSError("z"))
except OSError as error:
    print("raised", error)
print(next(s, None))


def cause() -> Generator[int]:
    try:
        yield 1
    except ValueError as error:
        raise TypeError("t") from error


c = cause()
next(c)
try:
    c.throw(ValueError("v"))
except TypeError as error:
    print(error, repr(error.__cause__))

# throw into finished and unstarted
for prime in (True, False):
    c = cause()
    if prime:
        for _ in c:
            pass
    try:
        c.throw(ValueError("late"))
    except ValueError as error:
        print("late", error)
    print(next(c, "end"))


def loops() -> Generator[int, bool, str]:
    for i in range(3):
        if (yield i):
            break
    else:
        return "all"
    return "broke"


for stopper in (1, 9):
    lo = loops()
    next(lo)
    try:
        for i in range(5):
            lo.send(i == stopper)
    except StopIteration as stop:
        w: str = stop.value
        print(w)


# A class makes its exception inside the generator, which can handle an error.
class Broken(Exception):
    def __init__(self) -> None:
        raise OSError("broken")


def handles() -> Generator[int]:
    try:
        yield 1
    except OSError as error:
        print("handled", error)
        yield 2


h = handles()
next(h)
print(h.throw(Broken))


# The value of a `StopIteration` is an attribute like any other.
class Done(StopIteration):
    def __init__(self) -> None:
        super().__init__(3)
        self.value = 9


done = Done()
nine: int = done.value
done.value, x = 1, 2
one: int = done.value
plain = StopIteration("a")
plain.value = "b"
text: str = plain.value
print(nine, one, done.args, x, text, plain.args)


class Holds:
    kept: int = StopIteration(3).value


print(Holds.kept)


# A generator that never ran is finished before its arguments go away.
seen: list[str] = []


class Watcher:
    def __init__(self, name: str) -> None:
        self.name = name

    def __del__(self) -> None:
        for item in watched:
            seen.append(f"item {item}")
        seen.append(self.name)


def watch(watcher: Watcher) -> Generator[int]:
    yield len(watcher.name)


watched = watch(Watcher("thrown"))
try:
    watched.throw(KeyError(1))
except KeyError as error:
    print(repr(error))
print(seen)


# Creating a group without arguments raises inside the generator, and an error
# in the argument itself does not reach it.
def guarded() -> Generator[int]:
    try:
        yield 1
    except (TypeError, KeyError):
        print("inside")
        yield 2


guard = guarded()
print(next(guard), guard.throw(ExceptionGroup))
guard = guarded()
errors: dict[str, ValueError] = {}
print(next(guard))
try:
    guard.throw(errors["missing"])
except KeyError as error:
    print("outside", error)
