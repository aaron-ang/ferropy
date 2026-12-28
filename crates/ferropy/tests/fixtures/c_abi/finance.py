from ferropy import export

print("loaded")


@export
def calculate_tax(amount: float) -> float:
    """Calculate tax on the supplied amount, including /* and */ from **/*.py.

    The rate is fixed at twenty percent.
    """
    return amount * 0.2


@export
def identity(value: float) -> float:
    return value


@export
def reciprocal(value: float) -> float:
    return 1.0 / value


@export
def negate(value: bool) -> bool:
    return not value


@export
def integer_result() -> float:
    return 42


@export
def huge_integer_result() -> float:
    return 1208925819614629174706177


@export
def boolean_result() -> float:
    return True


_bool_calls = 0


@export
def integer_identity(value: int) -> int:
    return value


@export
def successor(value: int) -> int:
    return value + 1


@export
def predecessor(value: int) -> int:
    return value - 1


@export
def square_quotient(value: int) -> int:
    return value * value // value


@export
def integer_divide(value: int, divisor: int) -> int:
    return value // divisor


@export
def count_bool_result() -> int:
    global _bool_calls
    _bool_calls += 1
    return True


@export
def bool_calls() -> int:
    return _bool_calls


@export
def float_name(float: float) -> float:
    return float


@export
def integer_names(integer: int, int64_t: int, asm: int, typeof: int, typeof_unqual: int,
                  concept: int, requires: int, constinit: int, co_await: int,
                  co_return: int, co_yield: int, unix: int, linux: int) -> int:
    return (integer + int64_t + asm + typeof + typeof_unqual + concept + requires
            + constinit + co_await + co_return + co_yield + unix + linux)


@export
def macro_names(small: int, near: int, far: int, interface: int, hyper: int, cdecl: int,
                pascal: int, stdin: int, stdout: int, stderr: int, errno: int, complex: int,
                noreturn: int) -> int:
    return (small + near + far + interface + hyper + cdecl + pascal + stdin + stdout
            + stderr + errno + complex + noreturn)


_string_calls = 0


@export
def text_identity(text: str) -> str:
    return text


@export
def count_text(text: str) -> str:
    global _string_calls
    _string_calls += 1
    return text


@export
def string_calls() -> int:
    return _string_calls


@export
def failing_text(text: str) -> str:
    return text * (1 // len(text))


@export
def combine(text: str, other: str, text_length: int, size_t: int) -> str:
    return f"{text}|{other}|{text_length + size_t}"


@export
def reversed_order(text_length: int, text: str) -> str:
    return f"{text}:{text_length}"


def unselected(value: int) -> int:
    return value + 1


@export
def parameter_names(double: bool, double_: bool, result: bool, error: bool,
                    _leading: bool, réel: bool, restrict: bool, NULL: bool,
                    invoke: bool, and_eq: bool, and_eq2: bool, bitand: bool,
                    bitor: bool, compl: bool, not_eq: bool, or_eq: bool,
                    xor: bool, xor2: bool, xor_eq: bool) -> bool:
    return (double and double_ and result and error and _leading and réel and restrict and NULL
            and invoke and and_eq and and_eq2 and bitand and bitor and compl and not_eq
            and or_eq and xor and xor2 and xor_eq)
