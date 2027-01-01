import exports
import helper
import typed.mod
import typed.sub.deep as deep
from pkg import core
from pkg.core import step as renamed
from typed import NAME, other, shadowed
from typed.sub import deep as again


def total(n: int) -> int:
    return helper.double(n) + core.step(n) + renamed(n)


def import_stub() -> None:
    try:
        import only.stub
    except ImportError as error:
        print(type(error).__name__)


def import_late() -> int:
    from late import VALUE

    return VALUE


print(shadowed, total(3), typed.mod.STEP, other.VALUE, NAME, deep is again, deep.VALUE)
import_stub()
print(import_late(), helper.__name__, exports.child.VALUE)
