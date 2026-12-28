import importlib
import os

from . import lazy
from .ns import deep

if os.environ.get("FERROPY_LATE") is not None:
    from . import late


def read() -> str:
    return late.NAME

importlib.import_module("pkg.extra")
