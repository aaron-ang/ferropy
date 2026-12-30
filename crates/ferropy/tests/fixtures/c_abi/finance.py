import typing
from typing import Optional, Union

__all__ = [
    "big_default",
    "bool_calls",
    "boolean_result",
    "calculate_tax",
    "combine",
    "count_bool_result",
    "count_text",
    "counted_default",
    "counted_optional_text",
    "defaulted_bool",
    "defaulted_float",
    "defaulted_integer",
    "defaulted_text",
    "expression_none_default",
    "failing_or_none",
    "failing_text",
    "flags_after",
    "flags_before",
    "float_default",
    "float_name",
    "huge_integer_result",
    "id_counter",
    "identity",
    "integer_default",
    "integer_divide",
    "integer_identity",
    "integer_names",
    "integer_result",
    "keep_flag",
    "macro_names",
    "mixed",
    "mixed_defaults",
    "names_default",
    "negate",
    "optional_bool",
    "optional_default_bool",
    "optional_default_float",
    "optional_default_integer",
    "optional_default_text",
    "optional_double",
    "optional_float",
    "optional_integer",
    "optional_none_default",
    "optional_restrict",
    "optional_text",
    "overflow_or_none",
    "parameter_names",
    "plain_flag",
    "predecessor",
    "rebound_default",
    "reciprocal",
    "result_attribute",
    "result_optional",
    "result_pipe",
    "result_reversed",
    "result_union",
    "reversed_order",
    "spelled_attribute",
    "spelled_optional",
    "spelled_pipe",
    "spelled_reversed",
    "spelled_union",
    "square_quotient",
    "string_calls",
    "successor",
    "tagged",
    "text_identity",
    "wrong_kind_or_none",
]


print("loaded")


def calculate_tax(amount: float) -> float:
    """Calculate tax on the supplied amount, including /* and */ from **/*.py.

    The rate is fixed at twenty percent.
    """
    return amount * 0.2


def identity(value: float) -> float:
    return value


def reciprocal(value: float) -> float:
    return 1.0 / value


def negate(value: bool) -> bool:
    return not value


def integer_result() -> float:
    return 42


def huge_integer_result() -> float:
    return 1208925819614629174706177


def boolean_result() -> float:
    return True


_bool_calls = 0


def integer_identity(value: int) -> int:
    return value


def successor(value: int) -> int:
    return value + 1


def predecessor(value: int) -> int:
    return value - 1


def square_quotient(value: int) -> int:
    return value * value // value


def integer_divide(value: int, divisor: int) -> int:
    return value // divisor


def count_bool_result() -> int:
    global _bool_calls
    _bool_calls += 1
    return True


def bool_calls() -> int:
    return _bool_calls


def float_name(float: float) -> float:
    return float


def integer_names(
    integer: int,
    int64_t: int,
    asm: int,
    typeof: int,
    typeof_unqual: int,
    concept: int,
    requires: int,
    constinit: int,
    co_await: int,
    co_return: int,
    co_yield: int,
    unix: int,
    linux: int,
) -> int:
    return (
        integer
        + int64_t
        + asm
        + typeof
        + typeof_unqual
        + concept
        + requires
        + constinit
        + co_await
        + co_return
        + co_yield
        + unix
        + linux
    )


def macro_names(
    small: int,
    near: int,
    far: int,
    interface: int,
    hyper: int,
    cdecl: int,
    pascal: int,
    stdin: int,
    stdout: int,
    stderr: int,
    errno: int,
    complex: int,
    noreturn: int,
) -> int:
    return (
        small
        + near
        + far
        + interface
        + hyper
        + cdecl
        + pascal
        + stdin
        + stdout
        + stderr
        + errno
        + complex
        + noreturn
    )


_string_calls = 0


def text_identity(text: str) -> str:
    return text


def count_text(text: str) -> str:
    global _string_calls
    _string_calls += 1
    return text


def string_calls() -> int:
    return _string_calls


def failing_text(text: str) -> str:
    return text * (1 // len(text))


def combine(text: str, other: str, text_length: int, size_t: int) -> str:
    return f"{text}|{other}|{text_length + size_t}"


def reversed_order(text_length: int, text: str) -> str:
    return f"{text}:{text_length}"


def unselected(value: int) -> int:
    return value + 1


def parameter_names(
    double: bool,
    double_: bool,
    result: bool,
    error: bool,
    _leading: bool,
    réel: bool,
    restrict: bool,
    NULL: bool,
    invoke: bool,
    and_eq: bool,
    and_eq2: bool,
    bitand: bool,
    bitor: bool,
    compl: bool,
    not_eq: bool,
    or_eq: bool,
    xor: bool,
    xor2: bool,
    xor_eq: bool,
) -> bool:
    return (
        double
        and double_
        and result
        and error
        and _leading
        and réel
        and restrict
        and NULL
        and invoke
        and and_eq
        and and_eq2
        and bitand
        and bitor
        and compl
        and not_eq
        and or_eq
        and xor
        and xor2
        and xor_eq
    )


def optional_integer(count: int | None) -> int | None:
    return count


def optional_float(value: float | None) -> float | None:
    return value


def optional_bool(flag: bool | None) -> bool | None:
    return flag


def optional_text(text: str | None) -> str | None:
    return text


def counted_optional_text(text: str | None) -> str | None:
    global _string_calls
    _string_calls += 1
    return text


def overflow_or_none(select: bool) -> int | None:
    return 1208925819614629174706177 if select else None


def wrong_kind_or_none(select: bool) -> int | None:
    return True if select else None


def failing_or_none(select: bool) -> int | None:
    if select:
        return 1 // len("")
    return None


def spelled_pipe(value: int | None) -> int:
    return -1 if value is None else value


def spelled_reversed(value: None | int) -> int:
    return -1 if value is None else value


def spelled_optional(value: Optional[int]) -> int:
    return -1 if value is None else value


def spelled_union(value: Union[int, None]) -> int:
    return -1 if value is None else value


def spelled_attribute(value: typing.Optional[int]) -> int:
    return -1 if value is None else value


def result_pipe(select: bool) -> str | None:
    return "pipe" if select else None


def result_reversed(select: bool) -> None | str:
    return "reversed" if select else None


def result_optional(select: bool) -> Optional[str]:
    return "optional" if select else None


def result_union(select: bool) -> Union[str, None]:
    return "union" if select else None


def result_attribute(select: bool) -> typing.Optional[str]:
    return "attribute" if select else None


def flags_before(has_count: int, count: int | None) -> int:
    return has_count + (0 if count is None else count)


def flags_after(count: int | None, has_count: int) -> int:
    return has_count + (0 if count is None else count)


def keep_flag(has_result: int, value: int | None) -> int | None:
    return None if has_result == 0 else value


def plain_flag(has_result: int) -> int:
    return has_result


def optional_double(double: float | None) -> float | None:
    return double


def optional_restrict(restrict: int | None) -> int | None:
    return restrict


def mixed(
    small: bool | None, count: int, ratio: float | None, text: str | None, last: int
) -> str:
    return f"{small!r}|{count}|{ratio!r}|{text!r}|{last}"


_next = 0
GLOBAL_VALUE = 1
NO_VALUE = None


def next_id() -> int:
    global _next
    _next += 1
    return _next


def id_counter() -> int:
    return _next


def defaulted_bool(flag: bool = True) -> bool:
    return flag


def defaulted_float(value: float = 0.5) -> float:
    return value


def defaulted_integer(value: int = 7) -> int:
    return value


def defaulted_text(text: str = "default") -> str:
    return text


def optional_default_integer(value: int | None = 3) -> int:
    return -1 if value is None else value


def optional_default_float(value: float | None = 0.25) -> float:
    return -1.0 if value is None else value


def optional_default_bool(value: bool | None = True) -> str:
    return repr(value)


def optional_default_text(value: str | None = "dflt") -> str:
    return "none" if value is None else value


def optional_none_default(value: int | None = None) -> int:
    return -1 if value is None else value


def expression_none_default(value: int | None = NO_VALUE) -> str:
    return repr(value)


def float_default(e: float = 2) -> str:
    return repr(e)


def integer_default(n: int = True) -> str:
    return repr(n)


def big_default(n: int = 10**30) -> str:
    return str(n)


def counted_default(value: int = next_id()) -> int:
    return value


def rebound_default(value: int = GLOBAL_VALUE) -> int:
    return value


GLOBAL_VALUE = 2


def mixed_defaults(
    required: int,
    defaulted: int = 2,
    /,
    keyword: int = 3,
    *,
    kwonly: int = 4,
    last: int,
) -> str:
    return f"{required}:{defaulted}:{keyword}:{kwonly}:{last}"


def names_default(x: int = 1, given_x: int = 2, has_x: int | None = 3) -> str:
    return f"{x}:{given_x}:{has_x}"


def tagged(text: str, tag: str = "tag") -> str:
    return f"{tag}:{text}"
