import shared

print("helpers runs", __name__, __package__)


def helper() -> int:
    return shared.VALUE + 1
