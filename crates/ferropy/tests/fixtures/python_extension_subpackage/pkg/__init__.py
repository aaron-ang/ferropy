from .core import Point, scale as sc
from .core import *
from . import sub
from .sub.mod import twice


def total(n: int) -> int:
    return sc(n) + twice(n) + sub.mod.twice(n)
