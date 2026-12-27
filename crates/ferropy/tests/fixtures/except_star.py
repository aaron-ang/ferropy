from collections.abc import Callable, Iterator


class Mine(ValueError):
    def __init__(self, code: int) -> None:
        super().__init__(code)
        self.code = code


class Store:
    def __init__(self) -> None:
        self.log: list[str] = []

    def work(self, name: str) -> str:
        try:
            if name:
                raise ExceptionGroup(name, [OSError("x"), KeyError(name)])
            result = "none"
        except* OSError as e:
            result = "os"
            self.log.append(repr(e))
        except* LookupError as e:
            result = f"{name}!"
            self.log.append(str(e))
        return result


def show(e: BaseException, depth: int = 0) -> None:
    print("  " * depth, repr(e), repr(e.__cause__))


def run(name: str, f: Callable[[], None]) -> None:
    print("==", name)
    try:
        f()
    except BaseException as e:
        show(e)
    else:
        print("ok")


def make() -> ExceptionGroup[Exception]:
    return ExceptionGroup("g", [ValueError(1), ExceptionGroup("n", [TypeError(2), Mine(3)]), KeyError(4)])


def items() -> Iterator[int]:
    try:
        yield 1
        raise ExceptionGroup("g", [ValueError(1), TypeError(2)])
    except* ValueError as e:
        yield len(e.exceptions)
        yield 2
    except* TypeError as e:
        yield len(e.exceptions) + 10
    finally:
        yield 5
    yield 6


# Re-raising, raising new exceptions and naming the matched group.
def bare() -> None:
    try:
        raise make()
    except* ValueError as e:
        show(e)
        raise


def named() -> None:
    try:
        raise make()
    except* ValueError as e:
        raise e


def new() -> None:
    try:
        raise make()
    except* ValueError:
        raise OSError("x")
    except* TypeError:
        raise OSError("y") from None
    except* KeyError:
        pass


def one() -> None:
    try:
        raise ValueError(1)
    except* ValueError as e:
        show(e)
        raise RuntimeError("r")


def onebare() -> None:
    try:
        raise ValueError(1)
    except* ValueError:
        raise


# Matching subclasses, nothing matching and base exception groups.
def mine() -> None:
    try:
        raise make()
    except* Mine as e:
        for x in e.exceptions:
            show(x)


def nomatch() -> None:
    try:
        raise ValueError(1)
    except* TypeError:
        pass


def both() -> None:
    try:
        raise make()
    except* ValueError:
        raise
    except* TypeError:
        raise OSError("x")


def base() -> None:
    try:
        raise BaseExceptionGroup("b", [SystemExit(3), ValueError(1)])
    except* ValueError:
        print("v")


# Nesting, values and the clauses that run with the others.
def nested() -> None:
    try:
        raise make()
    except* ValueError:
        try:
            raise
        except* OSError:
            pass
        finally:
            print("f")
    except* (TypeError, KeyError) as t:
        a, b = t.split(OSError)
        print(a)
        if b is not None:
            raise b


def values() -> None:
    n = 0
    try:
        k = 1
        raise make()
    except* ValueError as e:
        k = 2
        n += len(e.exceptions)
    except* TypeError as e:
        k = 3
        n += 10 * len(e.exceptions)
    except* KeyError:
        print(n)
        k = 9
    else:
        print("else")
    print(n, k)


def orelse() -> None:
    try:
        k = 1
    except* ValueError:
        k = 2
        raise
    except* TypeError:
        k = 5
    else:
        print("else", k)
    finally:
        print("finally")
    print(k)


def raises_all() -> int:
    try:
        x = [5].pop()
    except* ValueError as e:
        raise RuntimeError from e
    return x


def loop() -> int:
    for i in range(4):
        try:
            if i == 1:
                raise ExceptionGroup("x", [ValueError(i)])
            if i == 2:
                continue
            if i == 3:
                return i
        except* ValueError:
            print("caught", i)
        finally:
            print("end", i)
        print("after", i)
    return -1


# Values that clauses share with the rest of the function.
def moved() -> None:
    words = ["a"]
    try:
        raise make()
    except* ValueError:
        other = words
        other.append("b")
        print(other)
    except* TypeError:
        words.append("c")
    except* KeyError:
        print(words)


def closure() -> None:
    n = 0

    def bump() -> int:
        nonlocal n
        n += 1
        return n

    try:
        raise make()
    except* ValueError:
        print(bump())
    except* TypeError:
        print(bump())
    print(n)


def dele(a: str) -> None:
    try:
        raise ExceptionGroup("m", [ValueError(1), TypeError(2)])
    except* ValueError:
        del a
    except* TypeError:
        a = "new"
        print(a)


# Generators and methods.
def generated() -> None:
    for i in items():
        print(i)


def stored() -> None:
    s = Store()
    print(s.work("a"), s.work(""), s.log)


for name, f in [
    ("bare", bare), ("named", named), ("new", new), ("mine", mine), ("one", one), ("onebare", onebare),
    ("nomatch", nomatch), ("both", both), ("base", base), ("nested", nested), ("values", values),
    ("orelse", orelse), ("moved", moved), ("closure", closure), ("generated", generated), ("stored", stored),
]:
    run(name, f)
print(loop(), raises_all())
dele("k")
