from markers import api, mark

__all__ = ["_aliased", "_chosen", "greet"]


def prefix() -> str:
    return "Hello, "


def greet(name: str) -> str:
    """Return a greeting for the supplied name.

    The returned string includes the module's greeting prefix.

    Example:
        greet("Ada")
    """
    return prefix() + name


@mark
def _chosen() -> int:
    return 7


@api.native
def _aliased() -> int:
    return 8
