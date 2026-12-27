from collections.abc import Iterator


def twice() -> ExceptionGroup[Exception]:
    return ExceptionGroup("g", [ValueError(1), TypeError(2), KeyError(3)])


def names(fail: bool) -> str:
    try:
        if fail:
            raise twice()
        text = "body"
    except* ValueError:
        text = "value"
    except* (TypeError, KeyError):
        text = "other"

    def inner() -> str:
        return text + "!"

    return inner() + text


def loops() -> None:
    last = ""
    for i in range(3):
        try:
            if i:
                raise twice()
            word = "none"
        except* ValueError:
            for j in range(5):
                if j == i:
                    break
            word = f"v{i}"
        except* TypeError as t:
            while True:
                last += t.message
                word = "t"
                break
        except* KeyError:
            word = "k"
        print(word, last)


def outer() -> None:
    try:
        try:
            raise twice()
        except* ValueError as e:
            raise KeyError(e.message) from e
        except* KeyError as k:
            print(repr(k))
            assert False, "no"
    except* AssertionError as e:
        print("assert", e.exceptions)
    except* TypeError:
        print("type")
    except* KeyError as e:
        print(repr(e.exceptions[0]))


def lazily() -> Iterator[str]:
    kept = "kept"
    try:
        yield "a"
        raise twice()
    except* ValueError as v:
        first = v
        yield repr(v)
    except* TypeError:
        yield kept
        first = None
    except* KeyError as v:
        yield str(v)
        first = v
    yield repr(first)


def check(n: int) -> int:
    assert n > 1
    return n


def uncaught(n: int) -> int:
    try:
        value = check(n)
    except* TypeError:
        value = 0
    except* AssertionError as e:
        raise RuntimeError("bad") from e
    return value


loops()
outer()
for item in lazily():
    print(item)
print(names(True), names(False))
print(uncaught(3))
try:
    raise twice()
except* ValueError:
    total = 1
except* TypeError:
    total = 2
except* KeyError:
    total = 3
print(total)
