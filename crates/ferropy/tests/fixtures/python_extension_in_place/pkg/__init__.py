from pathlib import Path

from helpers import triple

from .core import Item
from .ns import deep
from .sub import mod

DATA = Path(__file__).parent.joinpath("data.txt").read_text()


def run(n: int) -> int:
    return triple(n) + mod.shift(n) + deep.OFFSET


def data() -> str:
    return DATA
