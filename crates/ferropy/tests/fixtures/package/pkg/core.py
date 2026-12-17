from . import helpers

STEP = helpers.add(1, 1)
print("core", __name__)


def twice(n: int) -> int:
    return helpers.add(n, n)
