from collections.abc import Callable
Err = ValueError
G = ExceptionGroup


class Own(KeyError):
    pass


def caught() -> str:
    try:
        int("x")
    except Err as e:
        return f"caught {type(e).__name__}"
    return "no"


def both(value: str) -> int:
    n = 0
    try:
        n = int(value)
    except (Err, TypeError):
        n = -1
    finally:
        print("done", n)
    return n


def star() -> None:
    try:
        raise G("g", [ValueError(1), TypeError("t")])
    except* Err as group:
        print("star", group.exceptions)
    except* TypeError:
        print("type")


def split() -> None:
    group = ExceptionGroup("g", [ValueError(1), TypeError("t")])
    print(group.split(Err)[0], group.subgroup(Err))


def make(kind: type[Exception], *args: object) -> Exception:
    return kind(*args)


def safe(kind: Callable[..., Exception], *args: object) -> str:
    try:
        e = kind(*args)
        return repr(e) + str(e)
    except TypeError:
        return "TypeError"


print(caught(), both("3"), both("z"))
star()
split()
print(repr(make(ValueError, 1, "a")), repr(make(KeyError, "k")), make(KeyError, "k"), repr(make(Own, "k")), make(Own))
print(repr(make(OSError, "one")), repr(make(OSError)), make(SyntaxError, "s"))
print(safe(ExceptionGroup, "m", [ValueError(1)]), safe(ExceptionGroup, "m"), safe(ExceptionGroup), safe(ExceptionGroup, 1, [ValueError()]))
print(safe(UnicodeDecodeError, 1))
kinds = [ValueError, KeyError, StopIteration]
for kind in kinds:
    try:
        raise kind("a")
    except (LookupError, Err) as e:
        print(type(e) is kind, repr(e))
    except StopIteration as e:
        print("stop", e.args)
base: type[BaseException] = SystemExit
try:
    raise base(3)
except SystemExit as e:
    print("exit", e.code)
print(Err("alias"), repr(Err()))
