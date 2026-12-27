"""Imports modules by computed names, some of them also by a statement."""

import doctest
import importlib
import sys

import shared


def untyped(x):
    """
    >>> import examples
    examples
    >>> examples.square(4)
    16
    >>> for call in examples.through_module, examples.through_submodule:
    ...     try:
    ...         call(4)
    ...     except NameError as error:
    ...         print(error)
    name 'unparsable' is not defined
    name 'broken' is not defined
    >>> try:
    ...     import unparsable
    ... except SyntaxError:
    ...     print("unparsable")
    unparsable
    """
    return x


def total(n: int) -> int:
    result = 0
    for i in range(n):
        result += i
    return result


def main() -> None:
    first = importlib.import_module("plugins." + untyped("first"))
    print(first.add(2, 3), first.package(), first.through_entry(5))
    print(first.Square(3).area(), first.loose(4), first.calls_loose(4))
    print(first.shared is shared is importlib.import_module("shared"))
    print(first is sys.modules["plugins.first"], first.__name__, first.add.__module__)
    # The entry runs a second time under its own name, as another module.
    print(first.entry() is sys.modules["app"], first.entry() is sys.modules["__main__"])
    try:
        first.divide(1, 0)
    except ZeroDivisionError as error:
        traceback = error.__traceback__.tb_next
        print(traceback.tb_frame.f_code.co_name, traceback.tb_lineno)
    try:
        importlib.import_module("uncompilable")
    except SyntaxError:
        print("uncompilable")
    print(doctest.testmod().failed)
    print("never" in sys.modules)


if __name__ == "__main__":
    if len(sys.argv) > 1:
        # A native function has no frame, so its caller answers instead.
        for name in sys.argv[1:]:
            print(importlib.import_module(name).caller())
    else:
        main()
