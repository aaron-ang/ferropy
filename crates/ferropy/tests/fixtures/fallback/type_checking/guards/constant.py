import typing as t
from typing import TYPE_CHECKING

if TYPE_CHECKING:
    import missing
else:
    from .loaded import from_else

if not TYPE_CHECKING:
    from .loaded import from_not

if t.TYPE_CHECKING:
    import missing
elif not t.TYPE_CHECKING:
    from .loaded import from_elif


def run():
    if not TYPE_CHECKING:
        from .loaded import from_function


run()
