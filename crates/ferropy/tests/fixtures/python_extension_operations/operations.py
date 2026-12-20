import itertools
import json
import math
import operator
import statistics
import unicodedata


def range_total(start: int, stop: int, step: int) -> int:
    total = 0
    for value in range(start, stop, step):
        total += value
    return total


def list_total(values: list[int]) -> int:
    total = 0
    for value in values:
        total += value
    return total


def list_operations(values: list[int], item: int, index: int) -> tuple[int, int, list[int]]:
    values.append(item)
    return len(values), values[index], values


def dict_operations(
    values: dict[str, int], key: str, default: int, item: int
) -> tuple[int, int, int, dict[str, int]]:
    before = values.get(key, default)
    values[key] = item
    return before, values[key], len(values), values


def integer_operations(value: int, divisor: int) -> tuple[int, int, int, int]:
    return abs(value), round(value, -2), value // divisor, value % divisor


def float_operations(left: float, right: float) -> tuple[float, float, float]:
    return left / right, left // right, left % right


def math_operations(value: float) -> tuple[float, int, int]:
    return math.fabs(value), math.floor(value), math.ceil(value)


def square_root(value: float) -> float:
    return math.sqrt(value)


def sums(values: list[float]) -> tuple[float, float]:
    return math.fsum(values), statistics.fmean(values)


def bit_operations(left: int, right: int, shift: int) -> tuple[int, int, int, int]:
    return (
        operator.and_(left, right),
        operator.xor(left, right),
        operator.lshift(left, shift),
        operator.rshift(right, shift),
    )


def text_operations(value: str) -> tuple[str, str, list[str], str]:
    return value.strip(), value.casefold(), value.split(), unicodedata.normalize("NFC", value)


def encode(values: list[int]) -> str:
    return json.dumps(values, separators=(",", ":"))


def accumulated(values: list[int]) -> list[int]:
    return list(itertools.accumulate(values))
