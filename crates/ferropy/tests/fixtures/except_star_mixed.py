import sys
import traceback


def show(label: str, exc: BaseException | None) -> None:
    print("==", label)
    if exc is None:
        print("none")
        return
    print(repr(exc), repr(exc.__context__), repr(exc.__cause__), exc.__suppress_context__)
    traceback.print_exception(exc, file=sys.stdout)


def group() -> None:
    raise ExceptionGroup("g", [ValueError(1), ExceptionGroup("n", [TypeError(2), KeyError(3)]), OSError(4)])


def naked(x: int) -> None:
    raise ValueError(x)


def simple() -> int:
    n = 0
    try:
        group()
    except* ValueError as e:
        n += 1
        print(repr(e), repr(sys.exception()))
    except* TypeError as e:
        n += 10
        print(repr(e), repr(sys.exception()))
    except* (KeyError, OSError) as e:
        n += 100
        print(repr(e), repr(e.__context__))
    else:
        n += 1000
    finally:
        n += 10000
    print(sys.exception())
    return n


def rest() -> None:
    try:
        group()
    except* ValueError:
        print("v")


def raises() -> None:
    try:
        group()
    except* ValueError as e:
        raise RuntimeError("new")
    except* TypeError as e:
        raise RuntimeError("from") from e
    except* KeyError:
        naked(9)


def reraises() -> None:
    try:
        group()
    except* ValueError:
        raise
    except* TypeError as e:
        raise e
    except* OSError:
        print("os")


def mixes() -> None:
    try:
        group()
    except* ValueError:
        raise
    except* TypeError as e:
        raise KeyError("k")


def wraps() -> None:
    try:
        naked(1)
    except* ValueError as e:
        show("wrapped", e)


def wrapped_raise() -> None:
    try:
        naked(1)
    except* ValueError:
        raise


def wrapped_other() -> None:
    try:
        naked(1)
    except* ValueError:
        raise OSError("o")


def unmatched() -> None:
    try:
        naked(1)
    except* TypeError:
        print("no")
    except* KeyError:
        print("no")


def bad_class(kind: object) -> None:
    try:
        naked(1)
    except* kind:  # type: ignore
        print("no")


def bad_later(kind: object) -> None:
    try:
        group()
    except* ValueError:
        raise OSError("lost")
    except* kind:  # type: ignore
        print("no")


def missing() -> None:
    try:
        group()
    except* ValueError:
        print("v")
    except* undefined_name:  # type: ignore
        print("no")


def cleared(how: int) -> None:
    try:
        raise ExceptionGroup("all", [ValueError(1), ValueError(2)])
    except* ValueError as e:
        e.__traceback__ = None
        if how == 0:
            raise RuntimeError("r")
        if how == 1:
            raise
        if how == 2:
            raise e


SAVED: list[BaseException] = []


def cleared_part(how: int) -> None:
    try:
        exc = ExceptionGroup("all", [ValueError(1), TypeError(2), OSError(3)])
        SAVED.append(exc)
        raise exc
    except* ValueError as e:
        e.__traceback__ = None
        SAVED.pop().__traceback__ = None
        if how == 1:
            raise RuntimeError("r")
        raise
    except* TypeError as e:
        raise


class Odd(ExceptionGroup):
    def split(self, kind):  # type: ignore
        return KIND


KIND: object = None


def odd() -> None:
    try:
        raise Odd("odd", [ValueError(1), TypeError(2)])
    except* ValueError as e:
        print("odd", repr(e))


class Derived(ExceptionGroup):
    def derive(self, excs):  # type: ignore
        return Derived("derived", excs)


def derived() -> None:
    try:
        raise Derived("d", [ValueError(1), TypeError(2)])
    except* ValueError as e:
        print(repr(e))


def nested() -> None:
    try:
        try:
            group()
        except* ValueError as e:
            print("inner", repr(e))
            try:
                naked(5)
            except* ValueError as f:
                print("deep", repr(f), repr(f.exceptions[0].__context__))
            print(repr(sys.exception()))
    except* (TypeError, KeyError) as e:
        show("outer", e)


def loops(n: int) -> int:
    total = 0
    for i in range(n):
        try:
            if i % 2:
                group()
            total += 1
        except* ValueError as e:
            for j in range(5):
                if j == 3:
                    break
                total += j
        except* Exception:
            total += 100
        finally:
            total += 7
        total += 1000
    return total


def unbinds() -> None:
    e = 1
    try:
        group()
    except* Exception as e:
        print("bound")
    print(e)


def returns() -> int:
    try:
        rest()
    except* TypeError:
        pass
    finally:
        print("finally")
    return 3


def base() -> None:
    try:
        raise KeyboardInterrupt("k")
    except* KeyboardInterrupt as e:
        print(type(e), repr(e))
        raise


def in_handler() -> None:
    try:
        naked(0)
    except ValueError:
        try:
            group()
        except* ValueError:
            raise KeyError("x")
        except* Exception:
            print(repr(sys.exception()))


def multi_line() -> None:
    try:
        naked(
            2)
    except* (
        ValueError,
        TypeError,
    ) as e:
        raise \
            e


def tb_locals(x: int) -> None:
    a = [x]
    try:
        naked(x)
    except* ValueError as e:
        tb = e.__traceback__
        assert tb is not None
        print(sorted(tb.tb_frame.f_locals), tb.tb_lineno, tb.tb_frame.f_locals["a"])


def widened() -> object:
    x: int | str | float | list[int] = 1
    out: list[object] = []
    try:
        x = 2
        group()
    except* ValueError:
        x = "text"
    except* TypeError:
        out.append(x)
        out.append(x + 1 if isinstance(x, int) else x)
        x = 1.5
    except* OSError:
        out.append(x)
        x = [1]
    out.append(x)
    return out


def arithmetic() -> object:
    x: int | str = 1
    try:
        x = 2
        group()
    except* ValueError:
        x = "text"
    except* TypeError:
        x = x * 2
    return x


def booleans() -> object:
    x: bool | str = True
    try:
        x = False
        group()
    except* ValueError:
        x = "text"
    except* TypeError:
        if x:
            print("truthy", x)
        else:
            print("falsy", x)
    return x


def optional() -> object:
    x: list[int] | None = None
    try:
        x = [1]
        group()
    except* ValueError:
        x = None
    except* TypeError:
        try:
            x.append(2)
        except AttributeError as e:
            print(e)
    return x


def deleted() -> object:
    x = 1
    try:
        group()
    except* ValueError:
        del x
    except* TypeError:
        print("next")
        return_value = x
        print(return_value)
    return 0


def names_after() -> object:
    e: object = 5
    try:
        group()
    except* ValueError as e:
        print(repr(e))
    except* TypeError:
        print(e)
    return e


def lists() -> object:
    xs = [1, 2]
    total = 0
    try:
        group()
    except* ValueError:
        xs = [3, 4, 5]
        xs.append(9)
    except* TypeError:
        for x in xs:
            total += x
        xs[0] = 100
    except* OSError:
        total += len(xs) + xs[0]
    return total, xs


class Watched(ExceptionGroup[Exception]):
    def __del__(self) -> None:
        print("dropped", self.message, repr(sys.exception()))


def drops(xs: list[BaseException]) -> None:
    try:
        raise xs.pop()
    except* ValueError:
        print("clause")


def attempt(label: str, f, *args) -> None:
    try:
        r = f(*args)
        print(label, r)
    except BaseException as exc:
        show(label, exc)


attempt("simple", simple)
for f in (rest, raises, reraises, mixes, wraps, wrapped_raise, wrapped_other, unmatched, missing, derived, nested, unbinds, returns, base, in_handler, multi_line, widened, arithmetic, booleans, optional, deleted, names_after, lists):
    attempt(f.__name__, f)
for kind in (1, int, ExceptionGroup, BaseExceptionGroup, (ValueError, 3), (ValueError, ExceptionGroup), (), Derived, (ValueError, (TypeError,))):
    attempt("bad " + str(kind), bad_class, kind)
    attempt("later " + str(kind), bad_later, kind)
for how in range(4):
    attempt("cleared", cleared, how)
for how in range(2):
    attempt("cleared_part", cleared_part, how)
parts: list[object] = [(None, None), (ExceptionGroup("p", [ValueError(3)]), None), (None, ValueError(7))]
if sys.version_info >= (3, 12):
    # CPython 3.11 crashes on these.
    parts += [None, (), (None,), (None, None, None), [None, None]]
for KIND in parts:
    attempt("odd " + str(KIND), odd)
attempt("drops", drops, [Watched("w", [ValueError(1)])])
attempt("loops", loops, 7)
attempt("locals", tb_locals, 4)
SAVED.clear()
rest()
