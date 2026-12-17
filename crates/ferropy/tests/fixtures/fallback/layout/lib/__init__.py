import os

NAMES = sorted(
    name for name in os.listdir(os.path.dirname(__file__)) if not name.startswith("__")
)
