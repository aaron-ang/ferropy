import os
import sys

import managers

calls = []


def profile(frame, event, argument):
    if event == "call" and frame.f_globals.get("__name__") == "managers":
        calls.append(frame.f_code.co_name)


if os.environ.get("FERROPY_EXTENSION"):
    sys.setprofile(profile)


class Recorder:
    def __init__(
        self,
        name,
        events,
        value=1,
        suppress=False,
        enter_error=None,
        exit_error=None,
    ):
        self.name = name
        self.events = events
        self.value = value
        self.suppress = suppress
        self.enter_error = enter_error
        self.exit_error = exit_error

    def __enter__(self):
        self.events.append((self.name, "enter"))
        if self.enter_error is not None:
            raise self.enter_error
        return self.value

    def __exit__(self, exc_type, exc_val, exc_tb):
        active = sys.exception()
        self.events.append(
            (
                self.name,
                "exit",
                None if exc_type is None else exc_type.__name__,
                None if exc_val is None else str(exc_val),
                exc_tb is not None,
                None if active is None else type(active).__name__,
            )
        )
        if self.exit_error is not None:
            raise self.exit_error
        return self.suppress


class OnlyEnter:
    def __enter__(self):
        raise AssertionError("must not be called when __exit__ is missing")


class OnlyExit:
    def __exit__(self, *args):
        raise AssertionError("must not be called when __enter__ is missing")


class InstanceOnly:
    def __init__(self):
        self.__enter__ = lambda: 1
        self.__exit__ = lambda *args: False


def check(label, fn):
    events = []
    try:
        outcome = ("ok", fn(events))
    except Exception as err:
        ctx = err.__context__
        outcome = (
            "err",
            type(err).__name__,
            None if ctx is None else type(ctx).__name__,
        )
    print(label, outcome, events)


# Normal single context manager & without `as`
check("single_normal", lambda ev: managers.single_normal(Recorder("a", ev, value=7)))
check("single_no_as", lambda ev: managers.single_no_as(Recorder("a", ev, value=7)))

# Unpacking target: success and failure (proving __exit__ runs on target error)
check(
    "unpack_ok",
    lambda ev: managers.unpack_target(Recorder("u", ev, value=(3, 4))),
)
check(
    "unpack_err_prop",
    lambda ev: managers.unpack_target(Recorder("u", ev, value=99)),
)
check(
    "unpack_err_suppress",
    lambda ev: managers.unpack_target(Recorder("u", ev, value=99, suppress=True)),
)

# Exception suppression, propagation, and replacement with __context__
check(
    "suppress",
    lambda ev: managers.raises_inside(Recorder("s", ev, suppress=True), True),
)
check(
    "propagate",
    lambda ev: managers.raises_inside(Recorder("p", ev, suppress=False), True),
)
check(
    "exit_raises_on_exc",
    lambda ev: managers.raises_inside(
        Recorder("r", ev, exit_error=ZeroDivisionError("exit")), True
    ),
)
check(
    "exit_raises_on_normal",
    lambda ev: managers.raises_inside(
        Recorder("r", ev, exit_error=ZeroDivisionError("exit")), False
    ),
)
check(
    "enter_raises",
    lambda ev: managers.raises_inside(
        Recorder("e", ev, enter_error=RuntimeError("enter")), False
    ),
)

# Multiple context managers: LIFO, inner suppresses, outer suppresses, inner enter fails
check(
    "multi_normal",
    lambda ev: managers.multiple_managers(
        Recorder("o", ev, value=2), Recorder("i", ev, value=5), False
    ),
)
check(
    "multi_inner_suppress",
    lambda ev: managers.multiple_managers(
        Recorder("o", ev, value=2), Recorder("i", ev, value=5, suppress=True), True
    ),
)
check(
    "multi_outer_suppress",
    lambda ev: managers.multiple_managers(
        Recorder("o", ev, value=2, suppress=True), Recorder("i", ev, value=5), True
    ),
)
check(
    "multi_inner_enter_fails",
    lambda ev: managers.multiple_managers(
        Recorder("o", ev, value=2),
        Recorder("i", ev, enter_error=ValueError("bad_inner")),
        False,
    ),
)

# Control flow: continue, break, return
check(
    "loop_control",
    lambda ev: managers.loop_control(Recorder("l", ev, value=1), [2, -1, 3, 20, 4]),
)

# Interaction with try/except/finally
check(
    "with_try_ok",
    lambda ev: managers.nested_with_try(Recorder("t", ev, value=9), False),
)
check(
    "with_try_prop",
    lambda ev: managers.nested_with_try(Recorder("t", ev, value=9), True),
)
check(
    "with_try_suppress",
    lambda ev: managers.nested_with_try(Recorder("t", ev, value=9, suppress=True), True),
)

# Protocol errors: missing __exit__, missing __enter__, instance-only methods
check("missing_exit", lambda ev: managers.single_no_as(OnlyEnter()))
check("missing_enter", lambda ev: managers.single_no_as(OnlyExit()))
check("instance_only", lambda ev: managers.single_no_as(InstanceOnly()))

if os.environ.get("FERROPY_EXTENSION"):
    sys.setprofile(None)
    assert not calls, calls
