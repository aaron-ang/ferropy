from ferropy import export

try:
    import broken
except ZeroDivisionError:
    broken = None


@export
def run() -> int:
    return 1
