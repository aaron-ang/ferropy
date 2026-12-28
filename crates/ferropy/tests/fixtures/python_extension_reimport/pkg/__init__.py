import os

from . import sub

if os.environ.get("FERROPY_LOAD_B") is not None:
    from .sub import b


def f() -> str:
    return sub.a.NAME
