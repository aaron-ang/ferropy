import contextlib
from typing import TYPE_CHECKING

try:
    if not TYPE_CHECKING:
        raise ValueError
except ValueError:
    from .loaded import from_except
else:
    from .loaded import from_try_else
finally:
    if not TYPE_CHECKING:
        from .loaded import from_finally

with contextlib.suppress(KeyboardInterrupt):
    while True:
        if not TYPE_CHECKING:
            raise KeyboardInterrupt
from .loaded import after_with


def run():
    try:
        return
    finally:
        if not TYPE_CHECKING:
            from .loaded import from_finally_after_return


run()

for _ in range(2):
    try:
        if TYPE_CHECKING:
            break
    finally:
        from .loaded import from_finally_in_loop
else:
    from .loaded import from_loop_else
