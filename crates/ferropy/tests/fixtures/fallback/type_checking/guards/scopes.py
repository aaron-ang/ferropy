from typing import TYPE_CHECKING


class Flags:
    TYPE_CHECKING = True


if Flags.TYPE_CHECKING:
    from .loaded import from_attribute


def run(TYPE_CHECKING):
    if TYPE_CHECKING:
        from .loaded import from_parameter


run(True)
