import sys


def run():
    if sys.platform == "none":
        from .loaded import from_platform


platform = sys.platform
sys.platform = "none"
run()
sys.platform = platform
