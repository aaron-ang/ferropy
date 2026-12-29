class Http(Exception):
    __match_args__ = ("status", "text")

    def __init__(self, status: int, text: str) -> None:
        super().__init__(status, text)
        self.status = status
        self.text = text


class NotFound(Http):
    def __init__(self, text: str) -> None:
        super().__init__(404, text)


class Quiet(Exception):
    pass


class Stop(SystemExit):
    pass


def name(e: BaseException) -> str:
    match e:
        case NotFound(text=t):
            return "missing " + t
        case Http(500 | 503, text):
            return "server " + text
        case Http(status, text) if status > 400:
            return f"client {status} {text}"
        case Http():
            return "http"
        case Quiet(args=()):
            return "quiet none"
        case Quiet(args=(str() | int(),)):
            return f"quiet one {len(e.args)}"
        case Quiet(args=(int(), *rest)):
            return f"quiet {len(rest)}"
        case KeyError():
            return "key"
        case ValueError(args=("a", int())):
            return f"value {len(e.args)}"
        case ValueError() | TypeError():
            return "vt"
        case Stop(code=3):
            return "stop 3"
        case SystemExit(code=c):
            return f"exit {c}"
        case _:
            return "other"


for e in [
    NotFound("x"), Http(500, "a"), Http(503, "b"), Http(404, "c"), Http(200, "d"),
    Quiet(), Quiet(1), Quiet(1, 2, 3), KeyError("k"), ValueError("a", 7), ValueError("a"), TypeError(),
    Stop(3), Stop(4), SystemExit("z"), SystemExit(), OSError("o"),
]:
    print(name(e))


def handle(n: int) -> str:
    try:
        if n:
            raise Http(n, "t")
        raise Quiet("q")
    except Exception as e:
        match e:
            case Http(status=s):
                return f"h {s}"
            case Quiet(args=a):
                return f"q {len(a)}"
            case _:
                raise
    return ""


print(handle(0), handle(4))


def items(xs: list[list[Exception] | dict[str, Exception] | int | str | Exception]) -> None:
    for x in xs:
        match x:
            case [Http(s, _), *_]:
                print("list", s)
            case {"e": Http(text=t)}:
                print("dict", t)
            case int() | str():
                print("scalar", x)
            case Exception():
                print("exc", x)


items([[Http(1, "u"), Quiet()], {"e": Http(2, "w")}, 3, "s", Quiet("z"), RuntimeError("r")])


class Lazy(Exception):
    def __init__(self, set_it: bool) -> None:
        if set_it:
            self.code = 5
        self.note = "n"


def odd(e: Exception | SystemExit) -> str:
    match e:
        case Lazy(code=5):
            return "five"
        case Lazy(note=n, args=a) if a:
            return n + str(len(a))
        case Lazy(args=_):
            return "lazy"
        case SystemExit(args=_, code=_):
            return "exit"
        case ArithmeticError(args=("z",)):
            return "zero"
        case UnicodeDecodeError(args=("utf-8", _, 1, *_)):
            return f"unicode {len(e.args)}"
        case ValueError():
            return "value"
    return "none"


print(odd(Lazy(True)), odd(Lazy(False)), odd(SystemExit(2)), odd(ZeroDivisionError("z")), odd(OverflowError()))
try:
    print(b"a\xff".decode())
except ValueError as e:
    print(odd(e), len(e.args))


# A pattern compares the value of a `StopIteration` as Python does.
class Done(StopIteration):
    pass


def finished(e: Exception) -> str:
    match e:
        case Done(value=1):
            return "one"
        case Done(value=str()):
            return "text"
        case Done(value=[2, _]):
            return "list"
        case Done(value=None):
            return "nothing"
    return "none"


print([finished(e) for e in (Done(1), Done("a"), Done([2, 3]), Done(), Done(2.5), StopIteration(1))])
