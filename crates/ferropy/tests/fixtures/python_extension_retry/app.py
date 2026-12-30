import os

from lib import a

if not os.path.exists("ready"):
    raise RuntimeError("not ready")

from lib import b


def run() -> str:
    return a.NAME + b.NAME
