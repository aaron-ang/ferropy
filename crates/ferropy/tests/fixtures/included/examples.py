from shared import frame

try:
    import unparsable
except SyntaxError:
    print("examples")

try:
    from plugins import broken
except SyntaxError:
    pass


def square(n: int) -> int:
    return n * n


def through_module(n: int) -> int:
    return unparsable.call(n)


def through_submodule(n: int) -> int:
    return broken.call(n)


def caller() -> str:
    return frame()
