attempts: list[int] = []


def select_value(use_value: int, value: int, default: int = 0) -> int:
    if use_value:
        return value
    return default
