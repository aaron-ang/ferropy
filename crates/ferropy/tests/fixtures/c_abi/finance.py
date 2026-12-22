from ferropy import export

print("loaded")


@export
def calculate_tax(amount: float) -> float:
    """Calculate tax on the supplied amount.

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


def unselected(value: int) -> int:
    return value + 1


@export
def parameter_names(double: bool, double_: bool, result: bool, error: bool,
                    _leading: bool, réel: bool, restrict: bool, NULL: bool) -> bool:
    return double and double_ and result and error and _leading and réel and restrict and NULL
