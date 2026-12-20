from ferropy import export

print("loaded")


@export
def calculate_tax(amount: float) -> float:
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
