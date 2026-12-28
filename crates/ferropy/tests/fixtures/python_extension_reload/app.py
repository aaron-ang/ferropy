import helpers
from ferropy import export


@export
def value() -> int:
    return helpers.get()
