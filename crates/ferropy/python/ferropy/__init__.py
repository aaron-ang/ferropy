from collections.abc import Callable
from typing import TypeVar

__all__ = ["native"]

_F = TypeVar("_F", bound=Callable[..., object])


def native(function: _F) -> _F:
    return function
