from typing import ContextManager


def single_normal(cm: ContextManager[int]) -> int:
    with cm as value:
        result = value + 10
    return result


def single_no_as(cm: ContextManager[int]) -> int:
    with cm:
        return 42


def unpack_target(cm: ContextManager[tuple[int, int]]) -> int:
    with cm as (left, right):
        return left + right


def raises_inside(cm: ContextManager[int], fail: bool) -> int:
    with cm as value:
        if fail:
            raise ValueError("boom")
        return value
    return -1


def multiple_managers(
    outer: ContextManager[int],
    inner: ContextManager[int],
    fail: bool,
) -> int:
    with outer as a, inner as b:
        if fail:
            raise KeyError("inner_boom")
        return a * 10 + b
    return -99


def loop_control(cm: ContextManager[int], items: list[int]) -> int:
    total = 0
    for item in items:
        with cm as bonus:
            if item < 0:
                continue
            if item > 10:
                break
            total += item + bonus
    return total


def nested_with_try(cm: ContextManager[int], fail: bool) -> str:
    log = ""
    try:
        with cm as value:
            log += f"enter:{value};"
            if fail:
                raise RuntimeError("inside")
            log += "ok;"
    except RuntimeError as err:
        log += f"caught:{err};"
    finally:
        log += "finally"
    return log
