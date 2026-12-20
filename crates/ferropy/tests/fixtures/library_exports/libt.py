import ferropy
from markers import api, mark


def prefix() -> str:
    return "Hello, "


@ferropy.export
def greet(name: str) -> str:
    return prefix() + name


@mark
def _chosen() -> int:
    return 7


@api.export
def _aliased() -> int:
    return 8
