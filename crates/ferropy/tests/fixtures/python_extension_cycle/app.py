from ferropy import export
import a
import b

try:
    import tomllib
except ImportError:
    tomllib = None


@export
def run() -> int:
    return a.get() + b.use()
