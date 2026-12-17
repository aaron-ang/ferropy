from importlib import resources

from ._extra import extra
from .core import greet


def banner():
    return resources.files(__name__).joinpath("banner.txt").read_text().strip()
