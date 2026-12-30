from collections.abc import Iterator


class AppError(Exception):
    def __init__(self, n: int) -> None:
        super().__init__(n)
        self.n = n


class Other(Exception):
    pass


def change(n: int) -> None:
    try:
        raise AppError(n)
    except AppError as error:
        error.n += 1
        error.args = (error.n, "changed")
        raise


def again() -> None:
    try:
        change(1)
    except Exception as error:
        print(repr(error))
        raise error


first = AppError(0)
try:
    again()
except AppError as error:
    print(error.n, error.args)
    first = error
print(first, first.args)
try:
    raise first
except AppError as error:
    print(error is first)


def last(count: int) -> Exception | None:
    found: Exception | None = None
    for i in range(count):
        try:
            if i % 2:
                raise AppError(i)
            raise ValueError(i)
        except (AppError, ValueError) as error:
            found = error
    return found


for count in range(3):
    outlives = last(count)
    print(outlives, repr(outlives), outlives is None, f"{outlives} {outlives!r}")
    if outlives is not None:
        print(outlives.args)
    if isinstance(outlives, AppError):
        print(outlives.n)


def link(cause: BaseException | None) -> None:
    raise RuntimeError("linked") from cause


for cause in (None, first):
    try:
        link(cause)
    except RuntimeError as error:
        print(repr(error.__cause__), error.__cause__ is cause)

try:
    try:
        raise Other("x")
    except Other as error:
        raise AppError(2) from error
except AppError as error:
    source = error.__cause__
    print(repr(source), isinstance(source, Other))
    error.__cause__ = None
    print(error.__cause__)
    error.__cause__ = ValueError()
    print(repr(error.__cause__))
try:
    raise ValueError(1) from None
except ValueError as error:
    print(error.__cause__, error.args)


class Made(Exception):
    def __init__(self) -> None:
        super().__init__("made")
        print("init")


def ordered(text: str) -> Other:
    print(text)
    return Other(text)


for kind in range(3):
    try:
        if kind == 0:
            raise Made from ordered("cause")
        if kind == 1:
            raise Made() from ordered("cause")
        raise ordered("raised") from Made
    except (Made, Other) as error:
        print(error, repr(error.__cause__))


def leave() -> list[str]:
    out: list[str] = []
    for i in range(6):
        try:
            if i % 2:
                raise Other(i)
            out.append(str(i))
        except Other as error:
            if i == 1:
                continue
            out.append(repr(error))
            if i == 5:
                break
    else:
        out.append("no break")
    return out


print(leave())


def shared(leaves: bool) -> None:
    def show() -> str:
        return str(error)

    for _ in range(1):
        try:
            raise Other("inside")
        except Other as error:
            print(show())
            if leaves:
                break
    try:
        print(show())
    except NameError:
        print("unbound")


shared(False)
shared(True)


def show_global() -> None:
    print(caught)


try:
    raise Other("global")
except Other as caught:
    show_global()
try:
    show_global()
except NameError:
    print("unbound")


def rebind() -> None:
    error: Exception | None = None
    try:
        raise Other(1)
    except Other as error:
        print(error)
        error = ValueError("new")
        print(error)
    try:
        raise Other(2)
    except Other as error:
        print(error)
        del error
    print("end")


rebind()


def nest() -> str:
    try:
        try:
            raise AppError(1)
        except AppError as outer:
            try:
                raise ValueError("w")
            except ValueError as inner:
                print(outer, inner)
            try:
                raise ValueError("z")
            except ValueError as outer:
                print(outer)
            return "returned"
        finally:
            print("finally")
    except Exception as error:
        return str(error)


print(nest())


def suspend() -> Iterator[int]:
    try:
        raise AppError(3)
    except AppError as error:
        yield error.n
        raise


try:
    for item in suspend():
        print(item)
except AppError as error:
    print(error.n, error.args)


def comprehend() -> None:
    try:
        raise Other("c")
    except Other as error:
        print([str(error) + str(i) for i in range(2)])
        parts = (str(error) + str(i) for i in range(2))
        for part in parts:
            print(part)


comprehend()


class Holder:
    def __init__(self) -> None:
        self.error: Exception | None = None

    def run(self, fails: bool) -> None:
        try:
            raise ValueError(1) if fails else Held(self)
        except Exception as error:
            self.error = error


class Held(Exception):
    def __init__(self, holder: Holder) -> None:
        super().__init__("held")
        self.holder = holder


holder = Holder()
holder.run(True)
print(holder.error)
holder.run(False)
print(holder.error)
held = holder.error
if isinstance(held, Held):
    print(held.holder is holder)

for value in (Other("inner"), (1, 2)):
    try:
        assert len("a") == 2, value
    except AssertionError as error:
        print(error, repr(error))

items: dict[int | str, int] = {}
for key in (5, "five"):
    try:
        print(items[key])
    except KeyError as error:
        print(error, repr(error), error.args)
