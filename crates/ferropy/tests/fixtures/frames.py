# Functions that read the frame of their caller, called through every kind
# of callable whose type does not say so, and callables that a native body
# may call.
import builtins
import contextvars
import functools
import inspect
import logging
import operator
import sys
import traceback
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
