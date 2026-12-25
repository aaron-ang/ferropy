import ferropy
from markers import api, mark


def prefix() -> str:
    return "Hello, "


@ferropy.export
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


@api.export
def _aliased() -> int:
    return 8
