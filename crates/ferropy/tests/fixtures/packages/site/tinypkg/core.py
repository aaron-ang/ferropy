import textwrap
import typing

if typing.TYPE_CHECKING:
    import unused


def greet(name):
    return textwrap.shorten(f"hello {name} " * 4, 24)


def lazy():
    import tinydep

    return tinydep.double(21), ascii(tinydep.MARK)
