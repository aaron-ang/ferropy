from ferropy import export
from .size import size


@export
def run(n: int) -> int:
    return size(n)
