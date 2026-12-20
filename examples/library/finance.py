import ferropy


@ferropy.export
def calculate_tax(amount: float, rate: float = 0.2) -> float:
    return amount * rate


@ferropy.export
def eligible(amount: float) -> bool:
    return amount >= 100.0
