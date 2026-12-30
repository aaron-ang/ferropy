class AppError(Exception):
    code: int = 1

    def __init__(self, message: str) -> None:
        super().__init__(message)
        self.message = message


class NotFound(AppError):
    code: int = 404


ERRORS: dict[str, type[AppError]] = {"app": AppError, "nf": NotFound}


def fail(name: str) -> None:
    raise ERRORS[name]("m " + name)


def is_error(error: AppError, name: str) -> bool:
    return isinstance(error, ERRORS[name])


for name in ("app", "nf"):
    try:
        fail(name)
    except AppError as e:
        print(type(e).__name__, type(e).code, e.message, e.args, is_error(e, "nf"))


def retry(errors: tuple[type[Exception], ...], n: int) -> str:
    try:
        if n:
            raise ValueError(n)
        return ["zero"][n + 1]
    except errors as e:
        return "handled " + type(e).__name__
    except Exception as e:
        return "missed " + type(e).__name__
    finally:
        print("done")


print(retry((ValueError,), 1), retry((ValueError,), 0), retry((IndexError, AppError), 0), retry((), 0))


def raiser(c: type[Exception]) -> str:
    try:
        raise c
    except Exception as e:
        return repr(e)


print(raiser(ValueError), raiser(KeyError))


class E2(Exception):
    pass


def raiser2(c: type[Exception], cause: type[Exception]) -> str:
    try:
        raise c("x") from cause
    except Exception as e:
        return repr(e) + repr(e.__cause__)


print(raiser2(E2, KeyError), raiser2(OSError, E2))
try:
    k = ERRORS["zz"]
except KeyError as e:
    print(e)


class Needs(E2):
    def __init__(self, code: int) -> None:
        super().__init__(code)


def wrong(c: type[E2]) -> E2:
    return c()


try:
    wrong(Needs)
except TypeError:
    print("type error")
print(repr(wrong(E2)))
