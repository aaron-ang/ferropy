from collections.abc import Callable


# The `repr` of the result, which also tells its type, or the exception's name.
def show(operation: Callable[..., object], *arguments: object) -> str:
    try:
        return repr(operation(*arguments))
    except Exception as error:
        return type(error).__name__
