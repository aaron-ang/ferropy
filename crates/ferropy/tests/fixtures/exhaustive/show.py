from collections.abc import Callable


# The `repr` of the result, which also tells its type, or the exception. Any
# other exception ends the program and fails the test.
def show(operation: Callable[[], object]) -> str:
    try:
        return repr(operation())
    except ZeroDivisionError:
        return "ZeroDivisionError"
    except OverflowError:
        return "OverflowError"
    except MemoryError:
        return "MemoryError"
    except IndexError:
        return "IndexError"
    except TypeError:
        return "TypeError"
    except ValueError:
        return "ValueError"
