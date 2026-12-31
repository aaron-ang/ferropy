from collections.abc import Coroutine, Generator
from types import TracebackType
from typing import Any


class Pause:
    def __init__(self, name: str) -> None:
        self.name = name

    def __await__(self) -> Generator[str, None, None]:
        yield self.name


class Lock:
    def __init__(self, name: str, swallow: bool = False) -> None:
        self.name = name
        self.swallow = swallow

    async def __aenter__(self) -> int:
        print("enter", self.name)
        await Pause("enter " + self.name)
        return len(self.name)

    async def __aexit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        trace: TracebackType | None,
    ) -> bool:
        await Pause("exit " + self.name)
        print("exit", self.name, kind is None, error, trace is None)
        return self.swallow


class Quiet:
    async def __aenter__(self) -> "Quiet":
        print("quiet in")
        return self

    async def __aexit__(self, *args: object) -> None:
        print("quiet out", "args" if args else "")


class Sub(Lock):
    async def __aenter__(self) -> int:
        return 10 + await super().__aenter__()

    async def __aexit__(
        self,
        kind: type[BaseException] | None,
        error: BaseException | None,
        trace: TracebackType | None,
    ) -> bool:
        print("sub")
        return await super().__aexit__(kind, error, trace)


class FailEnter(Quiet):
    async def __aenter__(self) -> "Quiet":
        raise KeyError("enter")


class FailExit(Quiet):
    async def __aexit__(self, *args: object) -> None:
        raise KeyError("exit")


class Both:
    def __enter__(self) -> str:
        return "sync"

    def __exit__(self, *args: object) -> None:
        print("sync out")

    async def __aenter__(self) -> bytes:
        return b"async"

    async def __aexit__(self, *args: object) -> None:
        print("async out")


async def plain() -> int:
    async with Lock("a") as n, Quiet() as q:
        print(n, type(q).__name__)
        await Pause("body")
        return n
    return -1


async def swallowed() -> str:
    async with Lock("sw", True):
        raise ValueError("gone")
    return "after"


async def raises() -> None:
    async with Quiet():
        async with Lock("r"):
            raise ValueError("up")


async def loop() -> int:
    total = 0
    for i in range(5):
        async with Lock(str(i)) as k:
            if i == 1:
                continue
            if i == 3:
                break
            total += k
    else:
        total = -1
    return total


async def family(lock: Lock) -> int:
    async with lock as n:
        return n


async def fails(q: Quiet) -> str:
    try:
        async with q:
            print("in")
            raise ValueError("body")
    except KeyError as e:
        return f"key {e}"
    except ValueError as e:
        return f"value {e}"


async def both() -> None:
    b = Both()
    with b as s:
        print(s)
    async with b as t:
        print(t)
    async with b, Lock("x") as (z):
        print(z)


def drive(c: Coroutine[str, None, object]) -> None:
    try:
        while True:
            print("  tick", c.send(None))
    except StopIteration as stop:
        print("done", stop.args)
    except Exception as e:
        print("raised", type(e).__name__, e)


for c in [plain(), swallowed(), raises(), loop(), family(Lock("f")), family(Sub("s")), fails(FailEnter()), fails(FailExit()), fails(Quiet()), both()]:
    drive(c)

c = plain()
c.send(None)
c.send(None)
try:
    c.close()
except RuntimeError as e:
    print("ignored")
d = plain()
d.send(None)
d.send(None)
d.throw(KeyError("thrown"))
try:
    d.send(None)
except KeyError as e:
    print("out", e)


async def closes() -> None:
    async with Quiet():
        await Pause("p")


e = closes()
e.send(None)
e.close()
f = closes()
f.send(None)
del f
print("end")
