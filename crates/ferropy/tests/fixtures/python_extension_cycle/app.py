import a
import b

try:
    import tomllib
except ImportError:
    tomllib = None


def run() -> int:
    return a.get() + b.use()
