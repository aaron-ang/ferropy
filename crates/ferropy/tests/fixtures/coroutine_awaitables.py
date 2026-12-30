from collections.abc import Generator, Iterator


class Tick:
    def __init__(self, value: int) -> None:
        self.value = value

    def __await__(self) -> Generator[int, None, int]:
        print("suspend", self.value)
        yield self.value
        print("resume", self.value)
        return self.value * 2


class Ready:
    def __await__(self) -> Generator[None, None, str]:
        return "ready"
        yield


class Louder(Tick):
    def __await__(self) -> Generator[int, None, int]:
        print("louder")
        return (yield from super().__await__()) + 1


def steps(value: int) -> Generator[int, None, int]:
    got = yield value
    print(got)
    return value + 1


class Through:
    def __init__(self, tick: Tick) -> None:
        self.tick = tick

    def __await__(self) -> Generator[int, None, int]:
        return steps(self.tick.value)


class Fails:
    def __await__(self) -> Generator[int, None, None]:
        raise StopIteration(4)
        yield 1


class Early:
    def __await__(self) -> Generator[int, None, None]:
        raise ValueError("early")


class Closed:
    def __await__(self) -> Generator[int, None, int]:
        closed = steps(1)
        closed.close()
        return closed


class Optional:
    def __init__(self, on: bool) -> None:
        self.on = on

    def __await__(self) -> Generator[int, None, int | None]:
        return 1 if self.on else None
        yield 1


async def either(x: Ready | Optional) -> str | int | None:
    return await x


async def ready() -> None:
    print(await Ready(), (await Ready()).upper(), len(await Ready()))
    await Ready()
    await Closed()
    print(await Optional(True), await Optional(False))
    print(await either(Ready()), await either(Optional(True)))
    print([await Ready() for _ in range(2)], f"{await Ready()}")
    try:
        await Fails()
    except RuntimeError as error:
        print(error, repr(error.__cause__))
    try:
        await Early()
    except ValueError as error:
        print(error)


async def catches(value: int) -> str:
    try:
        await Tick(value)
    except GeneratorExit:
        print("caught", value)
        return "kept"
    finally:
        print("inner finally")
    return "done"


async def cleanup() -> None:
    try:
        print(await catches(1))
        print("outer goes on")
    except GeneratorExit:
        print("outer exit")
        raise
    finally:
        await ready()
        print("outer finally")


async def deep(n: int) -> int:
    if n == 0:
        return await Through(Louder(5))
    return await deep(n - 1)


async def renames(value: int) -> int:
    try:
        return await Tick(value)
    except GeneratorExit:
        raise ValueError("renamed")


async def outer(value: int) -> int:
    try:
        return await renames(value)
    except ValueError as error:
        print("got", error)
        raise


async def stubborn() -> None:
    while True:
        try:
            await Tick(9)
        except GeneratorExit:
            print("no")
            await Ready()
            return


async def handled() -> None:
    try:
        await stubborn()
        print("unreachable")
    except BaseException as error:
        print("exit", isinstance(error, GeneratorExit))
        raise


def start() -> None:
    try:
        ready().send(None)
    except StopIteration:
        print("end")


start()
cleanup().send(None)
print("--")
deep(3).send(None)
print("--")
try:
    outer(3).send(None)
except ValueError as error:
    print("driver", error)
print("--")
handled().send(None)
print("--")
