from typing import NoReturn, Final

LIMIT: Final = 4


def parse(kind: int) -> int:
    try:
        value = 1
        if kind == 0:
            raise ValueError("a")
        value = 2
    except ValueError:
        value = 3
    return value


def parse_once(kind: int) -> str:
    try:
        if kind == 0:
            raise ValueError("a")
        value = "ok"
    except ValueError as e:
        value = str(e)
    finally:
        done = [kind]
    done.append(5)
    return value + str(done)


def fail(text: str) -> NoReturn:
    try:
        raise ValueError(text)
    finally:
        print("fail", text)


def always(kind: int) -> int:
    try:
        fail("x")
    except ValueError as error:
        if kind:
            raise TypeError(str(error)) from error
        return 1


def moved(items: list[int]) -> list[int]:
    copy = [n + 1 for n in items]
    try:
        copy.append(items[7])
        other = copy
    except IndexError:
        copy.append(-1)
        other = copy
    return other


def text_moves(a: str, b: str) -> str:
    out = a + b
    try:
        kept = out
        out += "z"
        if len(out) > 5:
            raise ValueError(out)
        return kept + out
    except ValueError as e:
        return out + str(e)


def delete(kind: int) -> str:
    text = "abc"
    try:
        if kind:
            raise KeyError(1)
        del text
        text = "new"
    except KeyError as error:
        text = f"{error}"
        del error
    return text


def rebinds(kind: int) -> str:
    error = "start"
    try:
        if kind:
            raise KeyError("k")
    except KeyError as error:
        print(error)
        error = "assigned"
        print(error)
    else:
        print(error)
    error = "end"
    return error


def loop_retry(limit: int) -> int:
    tries = 0
    while tries < 10:
        tries += 1
        try:
            if tries < limit:
                raise OSError("retry")
            result = tries * 10
        except OSError:
            continue
        else:
            break
    else_value = tries
    return else_value


def finally_loop(items: list[int]) -> int:
    total = 0
    try:
        for item in items:
            if item == 3:
                break
            if item == 2:
                continue
            total += item
    finally:
        for item in items:
            if item == 2:
                break
            total += 100
        while total < 1000:
            total *= 2
            if total == 400:
                continue
    return total


def swallow() -> int:
    while True:
        try:
            raise ValueError
        finally:
            return 3


def comp(limit: int) -> list[int]:
    try:
        return [12 // (3 - n) for n in range(limit)]
    except ZeroDivisionError:
        return [LIMIT]


def empty_tuple() -> str:
    try:
        raise ValueError("t")
    except ():
        return "none"
    except (ValueError, KeyError, OSError):
        return "tuple"


def not_caught() -> str:
    try:
        try:
            raise SystemExit(3)
        except Exception:
            return "wrong"
    except BaseException as e:
        return "base " + str(e)


def bare() -> str:
    try:
        raise KeyError
    except:
        try:
            raise
        except LookupError as e:
            return f"<{e}>"


for k in range(2):
    print(parse(k), parse_once(k), delete(k), rebinds(k))
    try:
        print(always(k))
    except TypeError as e:
        print("type", e)
        message = str(e)
        print(message)
print(moved([1]), text_moves("ab", "cd"), text_moves("abc", "def"))
print(loop_retry(3), loop_retry(30), finally_loop([1, 2, 3, 4]), swallow())
print(comp(3), comp(5), empty_tuple(), not_caught(), bare())

counter = 0
for n in range(3):
    try:
        counter += 1
        if n == 1:
            raise ValueError(n)
    except ValueError as e:
        e2 = f"{e}"
        print(e, e2)
        continue
    finally:
        print("n", n, counter)


def show() -> None:
    print(f)


for f in range(2):
    show()
try:
    raise ValueError("shared")
except ValueError as problem:
    print(problem, isinstance(problem, ValueError), isinstance(problem, (KeyError, TypeError)))
    print([f"{problem} {i}" for i in range(2)])
    for t in (f"{problem}{i}" for i in range(2)):
        print(t)
try:
    print("x")
except ValueError:
    raise
else:
    print("else")
finally:
    print("done")


def keyed(xs: list[int]) -> list[int]:
    try:
        raise ValueError("p")
    except ValueError as e:
        out = sorted(xs, key=lambda n: f"{e}{n}")
        print(max(xs, key=lambda n: len(str(e)) + n))
        print({f"{e}{n}": n for n in xs}, {f"{e}" for n in xs}, sorted(f"{n}{e}" for n in xs))
        print(1, str(e), e, sep="|")
        return out


print(keyed([3, 1, 2]))


def text(value: int) -> str:
    try:
        assert_ = 1
        if assert_:
            raise KeyError("a'b")
    except (KeyError, ValueError) as e:
        if isinstance(e, KeyError):
            print("key", e)
        else:
            print("value", e)
        if not isinstance(e, KeyError) or str(e):
            raise RuntimeError(f"{e}") from e
    return "no"


try:
    print(text(1))
except Exception as e:
    print(e)
    r = f"{e:}"
    print(r)
