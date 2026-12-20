from collections.abc import Callable
from typing import TypeVar

__all__ = ["export"]

_F = TypeVar("_F", bound=Callable[..., object])


def export(function: _F) -> _F:
    return function
