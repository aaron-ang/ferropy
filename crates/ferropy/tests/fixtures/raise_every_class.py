def fail(name: str) -> None:
    if name == "ArithmeticError":
        raise ArithmeticError("text")
    if name == "AssertionError":
        raise AssertionError("text")
    if name == "AttributeError":
        raise AttributeError("text")
    if name == "BaseException":
        raise BaseException("text")
    if name == "BlockingIOError":
        raise BlockingIOError("text")
    if name == "BrokenPipeError":
        raise BrokenPipeError("text")
    if name == "BufferError":
        raise BufferError("text")
    if name == "BytesWarning":
        raise BytesWarning("text")
    if name == "ChildProcessError":
        raise ChildProcessError("text")
    if name == "ConnectionAbortedError":
        raise ConnectionAbortedError("text")
    if name == "ConnectionError":
        raise ConnectionError("text")
    if name == "ConnectionRefusedError":
        raise ConnectionRefusedError("text")
    if name == "ConnectionResetError":
        raise ConnectionResetError("text")
    if name == "DeprecationWarning":
        raise DeprecationWarning("text")
    if name == "EOFError":
        raise EOFError("text")
    if name == "EncodingWarning":
        raise EncodingWarning("text")
    if name == "Exception":
        raise Exception("text")
    if name == "FileExistsError":
        raise FileExistsError("text")
    if name == "FileNotFoundError":
        raise FileNotFoundError("text")
    if name == "FloatingPointError":
        raise FloatingPointError("text")
    if name == "FutureWarning":
        raise FutureWarning("text")
    if name == "GeneratorExit":
        raise GeneratorExit("text")
    if name == "ImportError":
        raise ImportError("text")
    if name == "ImportWarning":
        raise ImportWarning("text")
    if name == "IndentationError":
        raise IndentationError("text")
    if name == "IndexError":
        raise IndexError("text")
    if name == "InterruptedError":
        raise InterruptedError("text")
    if name == "IsADirectoryError":
        raise IsADirectoryError("text")
    if name == "KeyError":
        raise KeyError("text")
    if name == "LookupError":
        raise LookupError("text")
    if name == "MemoryError":
        raise MemoryError("text")
    if name == "ModuleNotFoundError":
        raise ModuleNotFoundError("text")
    if name == "NameError":
        raise NameError("text")
    if name == "NotADirectoryError":
        raise NotADirectoryError("text")
    if name == "NotImplementedError":
        raise NotImplementedError("text")
    if name == "OSError":
        raise OSError("text")
    if name == "OverflowError":
        raise OverflowError("text")
    if name == "PendingDeprecationWarning":
        raise PendingDeprecationWarning("text")
    if name == "PermissionError":
        raise PermissionError("text")
    if name == "ProcessLookupError":
        raise ProcessLookupError("text")
    if name == "RecursionError":
        raise RecursionError("text")
    if name == "ReferenceError":
        raise ReferenceError("text")
    if name == "ResourceWarning":
        raise ResourceWarning("text")
    if name == "RuntimeError":
        raise RuntimeError("text")
    if name == "RuntimeWarning":
        raise RuntimeWarning("text")
    if name == "StopAsyncIteration":
        raise StopAsyncIteration("text")
    if name == "SyntaxError":
        raise SyntaxError("text")
    if name == "SyntaxWarning":
        raise SyntaxWarning("text")
    if name == "SystemError":
        raise SystemError("text")
    if name == "SystemExit":
        raise SystemExit("text")
    if name == "TabError":
        raise TabError("text")
    if name == "TimeoutError":
        raise TimeoutError("text")
    if name == "TypeError":
        raise TypeError("text")
    if name == "UnboundLocalError":
        raise UnboundLocalError("text")
    if name == "UnicodeError":
        raise UnicodeError("text")
    if name == "UnicodeWarning":
        raise UnicodeWarning("text")
    if name == "UserWarning":
        raise UserWarning("text")
    if name == "ValueError":
        raise ValueError("text")
    if name == "Warning":
        raise Warning("text")
    if name == "ZeroDivisionError":
        raise ZeroDivisionError("text")


fail("other")
fail("ZeroDivisionError")
