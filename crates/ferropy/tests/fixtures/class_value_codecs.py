def text(k: type[str], *args: object, **named: object) -> None:
    try:
        print(repr(k(*args, **named)))
    except (LookupError, TypeError, ValueError) as error:
        print(type(error).__name__)


def data(k: type[bytes], *args: object, **named: object) -> None:
    try:
        print(repr(k(*args, **named)))
    except (LookupError, TypeError, ValueError) as error:
        print(type(error).__name__)


text(str, b"abc", errors="missing")
text(str, encoding="missing")
text(str, b"", "missing", "missing")
text(str, b"abc", "missing")
text(str, b"\xff", "utf8", "missing")
text(str, b"a\xff", "ascii", "replace")
text(str, b"\xff", "utf8")
text(str, 3, "missing")
text(str, b"abc", errors=3)
data(bytes, "abc", "utf8", "missing")
data(bytes, "", "missing")
data(bytes, "\xe9", "ascii", "missing")
data(bytes, "\xe9", "ascii", "ignore")
data(bytes, "\xe9", "ascii")
data(bytes, 3, "missing")
data(bytes, encoding="missing")
data(bytes, "abc", 3)
data(bytes, "abc", errors="ignore")
data(bytes, b"abc", errors="ignore")
data(bytes, "abc", "ascii", errors="ignore")
data(bytes, "abc", errors="ignore\0")
data(bytes, "abc", "ascii", errors="ignore\0")
data(bytes, "abc", "ascii\0")
data(bytes, 3, "ascii\0")
data(bytes, "abc", 3, "ignore\0")
text(str, b"", "ascii\0")
text(str, 3, errors="ignore\0")
