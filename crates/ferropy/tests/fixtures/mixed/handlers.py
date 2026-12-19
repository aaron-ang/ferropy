# `try` statements that run natively, which `program` calls from source.
import sys
import weakref
from typing import cast


class Problem(ValueError):
    pass


def catch(kind: int) -> str:
    result = "start"
    try:
        try:
            if kind == 0:
                raise Problem("subclass")
            if kind == 1:
                return str(1 // 0)
            if kind == 2:
                raise KeyError("key")
            if kind == 3:
                raise OSError("unmatched")
            result = "none"
        except ValueError as error:
            result = f"value {error!r} {sys.exception()!r}"
        except (ZeroDivisionError, KeyError) as error:
            result = f"tuple {type(error).__name__} {error}"
        else:
            result += " else"
        finally:
            print("finally", kind, repr(sys.exception()))
        print("after", repr(sys.exception()))
    except OSError as error:
        result = f"outer {error}"
        print("outer", repr(sys.exception()))
    return result


# `except E as name` unbinds the name, which releases the exception.
def releases() -> bool:
    try:
        raise Problem("released")
    except Problem as error:
        ref = weakref.ref(error)
    return ref() is None


def flows(limit: int) -> list[int]:
    out = []
    for i in range(limit):
        try:
            if i == 1:
                continue
            if i == 3:
                break
            out.append(i)
        finally:
            out.append(-i)
    else:
        out.append(1000)
    while True:
        try:
            try:
                raise KeyError(len(out))
            finally:
                out.append(100)
        except KeyError:
            break
    for i in range(3):
        try:
            raise ValueError(i)
        except ValueError:
            if i == 0:
                continue
            out.append(i * 10)
    return out


def overrides(kind: int) -> int:
    for _ in range(2):
        try:
            if kind == 0:
                return 1
            raise ValueError("replaced")
        finally:
            if kind == 1:
                return 2
            if kind == 2:
                break
    return 3


def chains(kind: int) -> str:
    try:
        try:
            raise KeyError("inner")
        except KeyError:
            if kind == 0:
                raise
            if kind == 1:
                raise ValueError("middle")
            if kind == 2:
                raise ValueError("caused") from None
            return "handled"
        finally:
            if kind == 3:
                print("finally sees", repr(sys.exception()))
    except LookupError as error:
        return f"lookup {error!r} {sys.exception() is error}"
    except ValueError as error:
        return f"{error!r} {error.__context__!r} {error.__suppress_context__}"
    return "fell through"


def propagates(kind: int) -> int:
    try:
        if kind == 0:
            raise OSError("from try")
        return kind
    except KeyError:
        return -1
    finally:
        if kind == 1:
            raise RuntimeError("from finally")


# `try` statements inside a clause and a `finally` block, which leave the
# outer exception handled when they end.
def nests(item: int) -> str:
    try:
        raise KeyError("outer")
    except KeyError:
        try:
            raise ValueError("inner")
        except ValueError:
            pass
        print("restored", repr(sys.exception()))
        try:
            return str(10 // item)
        finally:
            try:
                raise OSError("in finally")
            except OSError:
                print("nested in finally", repr(sys.exception()))
            print("finally restored", repr(sys.exception()))


def more() -> list[str]:
    out = []
    n = 0
    while n < 3:
        n += 1
        try:
            if n == 2:
                continue
            out.append(f"body {n}")
        finally:
            out.append(f"finally {n}")
    try:
        try:
            pass
        except:
            out.append("not reached")
        else:
            raise KeyError("from else")
        finally:
            out.append("finally after else")
    except:
        out.append(f"bare {sys.exception()!r}")
    return out


def invalid() -> str:
    try:
        raise KeyError("raised")
    except cast(type[Exception], int):
        return "matched"
