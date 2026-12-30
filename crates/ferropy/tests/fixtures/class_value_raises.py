# A class makes its exception where the `raise` or the `throw` runs, and a value
# can hold either a class or an exception.
from collections.abc import Generator


class Broken(Exception):
    def __init__(self) -> None:
        raise OSError("broken")


def handles() -> Generator[int]:
    try:
        yield 1
    except (OSError, ValueError) as error:
        print("handled", repr(error))
        yield 2


def missing(classes: dict[str, type[Exception]]) -> type[Exception]:
    return classes["x"]


# The generator receives what making the exception raises, and its caller what
# reading the class raises.
def throw(raised: type[Exception]) -> None:
    g = handles()
    next(g)
    print(g.throw(raised))
    h = handles()
    next(h)
    try:
        h.throw(missing({}))
    except KeyError as error:
        print("caller", error)


throw(Broken)


def either(raised: type[Exception] | Exception) -> None:
    g = handles()
    next(g)
    print(g.throw(raised))
    try:
        raise raised
    except (OSError, ValueError) as error:
        print("raised", repr(error))


either(Broken)
either(ValueError)
either(ValueError(3))


def logged(raised: type[Exception] | Exception, name: str) -> type[Exception] | Exception:
    print(name)
    return raised


def chained(raised: type[Exception] | Exception, cause: type[Exception] | Exception | None) -> None:
    try:
        raise logged(raised, "exception") from cause
    except Exception as error:
        print(repr(error), repr(error.__cause__))
    try:
        raise KeyError from cause
    except Exception as error:
        print(repr(error), repr(error.__cause__))


chained(ValueError, KeyError)
chained(ValueError(1), KeyError(2))
chained(TypeError, None)
chained(Broken, KeyError)
chained(KeyError, Broken)


def caused(cause: type[Exception] | None) -> None:
    try:
        raise ValueError() from cause
    except ValueError as error:
        print(repr(error.__cause__))


caused(KeyError)
caused(None)


# A cause is not raised, so the group that it is part of stays the same.
def chain(cause: BaseException | type[BaseException]) -> None:
    try:
        raise RuntimeError() from cause
    except RuntimeError as error:
        print(repr(error.__cause__))


try:
    try:
        raise ExceptionGroup("g", [ValueError(), TypeError()])
    except* ValueError as part:
        chain(part)
        raise
except ExceptionGroup as result:
    print(repr(result))


# An exception whose cause fails is not raised either.
def fail(raised: BaseException | type[BaseException], cause: type[Exception]) -> None:
    try:
        raise raised from cause
    except OSError as error:
        print(repr(error))


try:
    try:
        raise ExceptionGroup("g", [ValueError(), TypeError()])
    except* ValueError as part:
        fail(part, Broken)
        raise
except ExceptionGroup as result:
    print(repr(result))


def broken() -> Exception:
    raise OSError("call")


def group() -> ExceptionGroup:
    return ExceptionGroup("g", [ValueError(), TypeError()])


def named_class() -> None:
    try:
        raise group()
    except* ValueError as part:
        try:
            raise part from Broken
        except OSError as error:
            print(repr(error))
        raise


def called() -> None:
    try:
        raise group()
    except* ValueError as part:
        try:
            raise part from broken()
        except OSError as error:
            print(repr(error))
        raise


def constructed() -> None:
    try:
        raise group()
    except* ValueError as part:
        try:
            raise part from Broken()
        except OSError as error:
            print(repr(error))
        raise


def empty() -> None:
    try:
        raise group()
    except* ValueError as part:
        try:
            raise part from ExceptionGroup("x", [])
        except ValueError:
            print("empty")
        raise


# This cause works, so the group is raised.
def works() -> None:
    try:
        raise group()
    except* ValueError as part:
        raise part from KeyError


for run in [named_class, called, constructed, empty, works]:
    try:
        run()
    except ExceptionGroup as result:
        print(repr(result), repr(result.exceptions[0].__cause__))


# Python 3.11 replaces a `StopIteration` thrown before the body starts.
class Stops(Exception):
    def __init__(self) -> None:
        raise StopIteration(5)


def numbers() -> Generator[int, None, None]:
    yield 1
    yield 2


async def number() -> int:
    return 1


def thrown(kind: type[Exception] | Exception, started: bool) -> None:
    generator = numbers()
    if started:
        next(generator)
    try:
        generator.throw(kind)
    except (StopIteration, RuntimeError, KeyError) as error:
        print(started, type(error).__name__, repr(error.__cause__))


async def throwing(kind: type[Exception]) -> None:
    thrown(kind, False)
    try:
        number().throw(kind)
    except (StopIteration, RuntimeError, KeyError) as error:
        print(type(error).__name__, repr(error.__cause__))


for kind in [StopIteration, Stops, KeyError]:
    thrown(kind, False)
    thrown(kind, True)
    try:
        throwing(kind).send(None)
    except StopIteration:
        print("finished")
thrown(StopIteration(3), False)
