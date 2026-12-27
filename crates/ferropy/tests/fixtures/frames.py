# Functions that read the frame of their caller, called through every kind
# of callable whose type does not say so, and callables that a native body
# may call.
import builtins
import contextvars
import dis
import functools
import inspect
import logging
import operator
import sys
import traceback
import weakref
from collections.abc import Callable
from typing import Protocol


class Thunk(Protocol):
    def __call__(self) -> object: ...


class Counter:
    def __init__(self) -> None:
        self.count = 0

    def __call__(self) -> int:
        self.count += 1
        return self.count


snapshot = locals


def through_callback(callback: Callable[[], object]) -> object:
    local = 1
    return callback()


def through_protocol(callback: Thunk) -> object:
    local = 1
    return callback()


def through_partial(callback: functools.partial[object]) -> object:
    local = 1
    return callback()


def through_evaluation(evaluate: Callable[[str], object]) -> object:
    local = 1
    return evaluate("local")


def through_list(callbacks: list[Callable[[], object]]) -> object:
    local = 1
    return callbacks[0]()


def through_map(evaluate: Callable[[str], object]) -> list[object]:
    local = 1
    return list(map(evaluate, ["local"]))


def through_key(evaluate: Callable[[str], int]) -> list[str]:
    first, second = 2, 1
    return sorted(["first", "second"], key=evaluate)


def through_optional_key(evaluate: Callable[[str], int] | None) -> list[str]:
    first, second = 2, 1
    return sorted(["first", "second"], key=evaluate)


def through_call(callback: Callable[[], object]) -> object:
    local = 1
    return contextvars.copy_context().run(operator.call, callback)


def through_keyword(evaluate: Callable[[str], int]) -> list[str]:
    names = ["first", "second"]
    first, second = 2, 1
    contextvars.copy_context().run(names.sort, key=evaluate)
    return names


def through_choice(callback: Callable[[], object], now: bool) -> object:
    local = 1
    call = operator.call if now else functools.partial
    return contextvars.copy_context().run(call, callback)


def through_unbound(callbacks: list[functools.partial[object]]) -> list[object]:
    local = 1
    return list(map(functools.partial.__call__, callbacks))


def through_subclass(
    kind: "type[map[object]]", evaluate: Callable[[str], object]
) -> list[object]:
    local = 1
    return list(contextvars.copy_context().run(kind, evaluate, ["local"]))


def through_method_of_call(callback: Callable[[], object]) -> object:
    local = 1
    return contextvars.copy_context().run(operator.call.__call__, callback)


class Holder:
    @property
    def callback(self) -> Callable[[], object]:
        return locals


def through_property(holder: Holder) -> object:
    local = 1
    return holder.callback()


def through_alias() -> object:
    local = 1
    return snapshot()


def through_module() -> object:
    local = 1
    return builtins.locals()


def through_sys() -> object:
    local = 1
    return sys._getframe().f_code.co_name


def through_inspect() -> object:
    frame = inspect.currentframe()
    return frame is not None and frame.f_code.co_name


def through_walk() -> object:
    frames = traceback.StackSummary.extract(traceback.walk_stack(None))
    return [frame.name for frame in frames][:1]


def through_logger(logger: logging.Logger) -> object:
    return logger.findCaller()[2]


def double(x: int) -> int:
    return x * 2


@functools.cache
def cached(x: int) -> int:
    return x + 1


# These run natively: each callee is known.
def known(x: int) -> int:
    return double(double(x))


def through_cache(x: int) -> int:
    return cached(x) + cached(x)


def through_instance(counter: Counter) -> int:
    return counter() + counter()


class Doubler:
    @functools.cache
    def double(self, x: int) -> int:
        return x * 2

    def run(self, x: int) -> int:
        return self.double(x) + self.double(x)


def through_getter(pairs: list[tuple[int, int]]) -> list[tuple[int, int]]:
    return sorted(pairs, key=operator.itemgetter(1))


def through_class(value: object) -> bool:
    return isinstance(value, type) and issubclass(value, Exception)


# These only pass the callable on.
def keeps(callback: Callable[[], object], kept: list[Callable[[], object]]) -> bool:
    kept.append(callback)
    return callable(callback) and isinstance(callback, object)


def names(result: object) -> object:
    if isinstance(result, dict):
        return sorted(name for name in result if not name.startswith("__"))
    return result


print(names(through_callback(locals)), "callback" in through_callback(vars))
print(names(through_callback(dir)))
print(through_callback(globals) is globals())
print(names(through_protocol(locals)))
print(through_partial(functools.partial(eval, "local")))
print(through_evaluation(eval), names(through_list([locals])))
print(through_map(eval), through_key(eval))
print(through_optional_key(eval), names(through_call(locals)))
print(through_keyword(eval), names(through_choice(locals, True)))
print(through_unbound([functools.partial(eval, "local")]))
print(through_subclass(map, eval), names(through_method_of_call(locals)))
print(names(through_property(Holder())))
print(names(through_alias()), names(through_module()))
print(through_sys(), through_inspect())
print(through_walk(), through_logger(logging.getLogger()))
print(known(2), through_cache(3), through_instance(Counter()))
print(through_class(ValueError), through_class(int), through_class(1))
print(Doubler().run(4), through_getter([(1, 2), (2, 1)]))
kept = []
print(keeps(locals, kept), kept == [locals])


# The frames of tracebacks from native functions: their callers, positions
# and variables.
class Box:
    def __init__(self, size: int) -> None:
        self.size = size

    def __repr__(self) -> str:
        return f"Box({self.size})"

    def split(self, by: int) -> int:
        half = self.size // 2
        return half // by

    def forget(self, by: int) -> int:
        size = self.size
        del self
        return size // by

    def replace(self, other: "Box") -> int:
        self = other
        return 1 // self.size


class Lid(Box):
    def split(self, by: int) -> int:
        kept = by + 1
        return super().split(by) + kept


def rebound(x: int, y: int) -> int:
    x = x + 1
    y -= y
    return x // y


def unbound(x: int, y: int) -> int:
    z = x
    del x
    return z // y


def not_yet_bound(x: int) -> int:
    before = 1.5
    failed = x // 0
    after = failed
    return after


def in_loop(items: list[int]) -> int:
    total = 0
    for item in items:
        total += 10 // item
    return total


def in_branch(x: int, flag: bool) -> int:
    if flag:
        only = "a"
        return len(only) // x
    return x


def grown(x: int) -> int:
    items: list[int] = []
    items.append(x)
    items.append(x + 1)
    return items[x]


def large(x: int) -> int:
    x = x * 10**30
    return x // 0


def raised(x: int) -> int:
    message = f"x is {x}"
    raise ValueError(message)


class Broken(Exception):
    def __init__(self) -> None:
        raise ValueError("broken")


def raises_broken(x: int) -> int:
    y = x + 1
    raise Broken


def raises_from_broken(x: int) -> int:
    y = x + 1
    raise ValueError(y) from Broken


def outer(x: int) -> int:
    twice = x * 2
    return inner(twice) + 1


def inner(x: int) -> int:
    zero = x - x
    return x // zero


def python(x: int) -> int:
    scope = locals()
    return x // (len(scope) - 1)


def calls_python(x: int) -> int:
    y = x + 1
    return python(y)


def handled(x: int) -> int:
    try:
        return x // 0
    except ZeroDivisionError as error:
        kept = str(error)
        x = len(kept)
    return x // 0


def replaced(x: int) -> int:
    try:
        return x // 0
    except ZeroDivisionError as error:
        y = x + 1
        raise ValueError(y) from error


def cleaned(x: int) -> int:
    try:
        x = x + 1
        return x // 0
    finally:
        x = 7
        done = True


def sees(x: int, seen: list[object]) -> int:
    y = x + 1
    try:
        y = y // 0
    except ZeroDivisionError as error:
        captured = traceback.TracebackException.from_exception(
            error, capture_locals=True
        )
        seen.append(captured.stack[0].locals)
        y = 5
    return y


def shown(scope):
    return sorted((name, repr(value)) for name, value in scope.items())


# 3.12 leaves a frame that called a Python function directly at the inline
# cache of its call.
def instruction(code, lasti):
    return max(found.offset for found in dis.get_instructions(code) if found.offset <= lasti)


def position(frame):
    return frame.f_code.co_name, frame.f_lineno, instruction(frame.f_code, frame.f_lasti)


def inspect_frames(call):
    try:
        call()
    except Exception as error:
        while error is not None:
            print(repr(error))
            entry = error.__traceback__
            while entry is not None:
                frame = entry.tb_frame
                if frame.f_code.co_name not in {"inspect_frames", "<lambda>"}:
                    lasti = instruction(frame.f_code, entry.tb_lasti)
                    print(position(frame), entry.tb_lineno, lasti)
                    print("   ", shown(frame.f_locals))
                    callers = []
                    while (frame := frame.f_back) is not None:
                        callers.append(frame.f_code.co_name)
                    print("   ", callers[: callers.index("inspect_frames")])
                entry = entry.tb_next
            error = error.__cause__


inspect_frames(lambda: Box(6).split(0))
inspect_frames(lambda: Box(6).forget(0))
inspect_frames(lambda: Box(6).replace(Box(0)))
inspect_frames(lambda: Lid(8).split(0))
inspect_frames(lambda: rebound(1, 2))
inspect_frames(lambda: unbound(1, 0))
inspect_frames(lambda: not_yet_bound(1))
inspect_frames(lambda: in_loop([5, 2, 0]))
inspect_frames(lambda: in_branch(0, True))
inspect_frames(lambda: grown(4))
inspect_frames(lambda: large(3))
inspect_frames(lambda: raised(3))
inspect_frames(lambda: raises_broken(3))
inspect_frames(lambda: raises_from_broken(3))
inspect_frames(lambda: outer(3))
inspect_frames(lambda: calls_python(3))
inspect_frames(lambda: handled(3))
inspect_frames(lambda: replaced(3))
seen = []
print(sees(1, seen), [sorted(scope.items()) for scope in seen])


# `finally` raises the error again, which moves the frame's position.
try:
    cleaned(1)
except ZeroDivisionError as error:
    entry = error.__traceback__
    entry = entry and entry.tb_next
    print(entry and (entry.tb_lineno, entry.tb_lasti, shown(entry.tb_frame.f_locals)))


# A frame that a caught error's traceback holds keeps nothing alive past
# the clause that caught it.
class Noisy(ValueError):
    def __del__(self) -> None:
        print("freed", *self.args)


def frees(errors: list[Noisy]) -> None:
    held = errors.pop()
    try:
        raise errors.pop()
    except Noisy as error:
        print("handled", error)
    print("after the clause")
    held = errors.pop()
    print("rebound", held)


frees([Noisy("second"), Noisy("caught"), Noisy("first")])


# Clearing the frame of a running function does not outlast the function.
class Token:
    def __repr__(self) -> str:
        return "Token()"


def clears(token: Token, x: int, kept: list[BaseException]) -> int:
    try:
        return x // 0
    except ZeroDivisionError as error:
        kept.append(error)
        traceback.clear_frames(error.__traceback__)
        x = 5
    return x


token = Token()
alive = weakref.ref(token)
errors: list[BaseException] = []
print(clears(token, 1, errors))
entry = errors[0].__traceback__
print(entry and shown(entry.tb_frame.f_locals)[1:])
del token, entry
errors.clear()
print(alive())
