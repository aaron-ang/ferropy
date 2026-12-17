import os
from importlib import resources

from ._extra import extra
from .core import greet


def banner():
    return resources.files(__name__).joinpath("banner.txt").read_text().strip()


def beside():
    with open(os.path.join(os.path.dirname(__file__), "banner.txt")) as file:
        return file.read().strip()
