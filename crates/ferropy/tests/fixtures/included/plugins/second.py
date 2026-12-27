from . import first

print("second", hasattr(first, "add"))


def triple(n: int) -> int:
    return n * 3


def total_of(n: int) -> int:
    import app

    return app.total(n) + first.add(n, n)
