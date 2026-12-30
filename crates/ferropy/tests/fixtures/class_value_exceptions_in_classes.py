from types import TracebackType


class Gate:
    def __init__(self, kind: type[Exception]) -> None:
        self.kind = kind

    def __enter__(self) -> "Gate":
        return self

    def __exit__(
        self, kind: type[BaseException] | None, value: BaseException | None, trace: TracebackType | None
    ) -> bool:
        print(kind is None, value, trace is None)
        if value is not None:
            print(type(value) is self.kind, type(value).__name__, isinstance(value, self.kind))
        return True


class Strict(Gate):
    def __exit__(
        self, kind: type[BaseException] | None, value: BaseException | None, trace: TracebackType | None
    ) -> bool:
        return super().__exit__(kind, value, trace) and kind is not None


class Kinds:
    def __init__(self) -> None:
        self.kind: type[Exception] = ValueError
        self.other: type[Exception] | None = None

    def make(self, k: type[Exception], o: type[Exception] | None) -> Exception:
        print(k is ValueError, k("x"), o is None, k.__name__, self.kind)
        c = type(ValueError("x"))
        print(c.__name__, c is ValueError)
        self.kind = k
        self.other = o
        if o is not None:
            return o("other")
        return self.kind("own")

    @classmethod
    def pick(cls, value: type[Exception]) -> type[Exception]:
        return value


with Gate(ValueError):
    raise ValueError("x")
with Strict(KeyError):
    raise ValueError("y")
with Gate(KeyError):
    pass
kinds = Kinds()
print(repr(kinds.make(KeyError, None)), repr(kinds.make(OSError, ValueError)), kinds.kind, kinds.other)
print(Kinds.pick(ValueError))


class Named(Exception):
    def show(self) -> None:
        print(type(self).__name__)

    def lab(self) -> str:
        return f"{type(self).__name__}: x"


class Derived(Named):
    pass


Named().show()
print(Derived().lab())
try:
    raise Derived()
except Exception as e:
    print(type(e).__name__, f"{type(e).__name__}")
