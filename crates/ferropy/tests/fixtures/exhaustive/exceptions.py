def fail(name: str) -> None:
    if name == "ArithmeticError":
        raise ArithmeticError("text")
    if name == "AssertionError":
        raise AssertionError("text")
    if name == "AttributeError":
        raise AttributeError("text")
    if name == "BaseException":
        raise BaseException("text")
    if name == "BaseExceptionGroup":
        raise BaseExceptionGroup("text", [GeneratorExit("part")])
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
    if name == "EnvironmentError":
        raise EnvironmentError("text")
    if name == "Exception":
        raise Exception("text")
    if name == "ExceptionGroup":
        raise ExceptionGroup("text", [ValueError("part"), OSError("part")])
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
    if name == "IOError":
        raise IOError("text")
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
    if name == "StopIteration":
        raise StopIteration("text")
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
    if name == "UnicodeDecodeError":
        print(b"a\xff".decode())
    if name == "UnicodeEncodeError":
        print("a\u00e9".encode("ascii"))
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


# The first clause that takes the exception. Each class comes before its bases.
def catch(name: str) -> str:
    try:
        fail(name)
    except ExceptionGroup:
        return "ExceptionGroup"
    except UnicodeDecodeError:
        return "UnicodeDecodeError"
    except UnicodeEncodeError:
        return "UnicodeEncodeError"
    except BrokenPipeError:
        return "BrokenPipeError"
    except ConnectionAbortedError:
        return "ConnectionAbortedError"
    except ConnectionRefusedError:
        return "ConnectionRefusedError"
    except ConnectionResetError:
        return "ConnectionResetError"
    except TabError:
        return "TabError"
    except BlockingIOError:
        return "BlockingIOError"
    except BytesWarning:
        return "BytesWarning"
    except ChildProcessError:
        return "ChildProcessError"
    except ConnectionError:
        return "ConnectionError"
    except DeprecationWarning:
        return "DeprecationWarning"
    except EncodingWarning:
        return "EncodingWarning"
    except FileExistsError:
        return "FileExistsError"
    except FileNotFoundError:
        return "FileNotFoundError"
    except FloatingPointError:
        return "FloatingPointError"
    except FutureWarning:
        return "FutureWarning"
    except ImportWarning:
        return "ImportWarning"
    except IndentationError:
        return "IndentationError"
    except IndexError:
        return "IndexError"
    except InterruptedError:
        return "InterruptedError"
    except IsADirectoryError:
        return "IsADirectoryError"
    except KeyError:
        return "KeyError"
    except ModuleNotFoundError:
        return "ModuleNotFoundError"
    except NotADirectoryError:
        return "NotADirectoryError"
    except NotImplementedError:
        return "NotImplementedError"
    except OverflowError:
        return "OverflowError"
    except PendingDeprecationWarning:
        return "PendingDeprecationWarning"
    except PermissionError:
        return "PermissionError"
    except ProcessLookupError:
        return "ProcessLookupError"
    except ResourceWarning:
        return "ResourceWarning"
    except RuntimeWarning:
        return "RuntimeWarning"
    except SyntaxWarning:
        return "SyntaxWarning"
    except TimeoutError:
        return "TimeoutError"
    except UnboundLocalError:
        return "UnboundLocalError"
    except UnicodeError:
        return "UnicodeError"
    except UnicodeWarning:
        return "UnicodeWarning"
    except UserWarning:
        return "UserWarning"
    except ZeroDivisionError:
        return "ZeroDivisionError"
    except ArithmeticError:
        return "ArithmeticError"
    except AssertionError:
        return "AssertionError"
    except AttributeError:
        return "AttributeError"
    except BufferError:
        return "BufferError"
    except EOFError:
        return "EOFError"
    except ImportError:
        return "ImportError"
    except LookupError:
        return "LookupError"
    except MemoryError:
        return "MemoryError"
    except NameError:
        return "NameError"
    except OSError:
        return "OSError"
    except ReferenceError:
        return "ReferenceError"
    except RuntimeError:
        return "RuntimeError"
    except StopAsyncIteration:
        return "StopAsyncIteration"
    except StopIteration:
        return "StopIteration"
    except SyntaxError:
        return "SyntaxError"
    except SystemError:
        return "SystemError"
    except TypeError:
        return "TypeError"
    except ValueError:
        return "ValueError"
    except Warning:
        return "Warning"
    except BaseExceptionGroup:
        return "BaseExceptionGroup"
    except Exception:
        return "Exception"
    except GeneratorExit:
        return "GeneratorExit"
    except SystemExit:
        return "SystemExit"
    except BaseException:
        return "BaseException"
    return "nothing"


# Every class that the exception is an instance of.
def classes(error: BaseException) -> list[str]:
    found: list[str] = []
    if isinstance(error, ExceptionGroup):
        found.append("ExceptionGroup")
    if isinstance(error, BaseExceptionGroup):
        found.append("BaseExceptionGroup")
    if isinstance(error, UnicodeDecodeError):
        found.append("UnicodeDecodeError")
    if isinstance(error, UnicodeEncodeError):
        found.append("UnicodeEncodeError")
    if isinstance(error, BrokenPipeError):
        found.append("BrokenPipeError")
    if isinstance(error, ConnectionAbortedError):
        found.append("ConnectionAbortedError")
    if isinstance(error, ConnectionRefusedError):
        found.append("ConnectionRefusedError")
    if isinstance(error, ConnectionResetError):
        found.append("ConnectionResetError")
    if isinstance(error, TabError):
        found.append("TabError")
    if isinstance(error, BlockingIOError):
        found.append("BlockingIOError")
    if isinstance(error, BytesWarning):
        found.append("BytesWarning")
    if isinstance(error, ChildProcessError):
        found.append("ChildProcessError")
    if isinstance(error, ConnectionError):
        found.append("ConnectionError")
    if isinstance(error, DeprecationWarning):
        found.append("DeprecationWarning")
    if isinstance(error, EncodingWarning):
        found.append("EncodingWarning")
    if isinstance(error, FileExistsError):
        found.append("FileExistsError")
    if isinstance(error, FileNotFoundError):
        found.append("FileNotFoundError")
    if isinstance(error, FloatingPointError):
        found.append("FloatingPointError")
    if isinstance(error, FutureWarning):
        found.append("FutureWarning")
    if isinstance(error, ImportWarning):
        found.append("ImportWarning")
    if isinstance(error, IndentationError):
        found.append("IndentationError")
    if isinstance(error, IndexError):
        found.append("IndexError")
    if isinstance(error, InterruptedError):
        found.append("InterruptedError")
    if isinstance(error, IsADirectoryError):
        found.append("IsADirectoryError")
    if isinstance(error, KeyError):
        found.append("KeyError")
    if isinstance(error, ModuleNotFoundError):
        found.append("ModuleNotFoundError")
    if isinstance(error, NotADirectoryError):
        found.append("NotADirectoryError")
    if isinstance(error, NotImplementedError):
        found.append("NotImplementedError")
    if isinstance(error, OverflowError):
        found.append("OverflowError")
    if isinstance(error, PendingDeprecationWarning):
        found.append("PendingDeprecationWarning")
    if isinstance(error, PermissionError):
        found.append("PermissionError")
    if isinstance(error, ProcessLookupError):
        found.append("ProcessLookupError")
    if isinstance(error, ResourceWarning):
        found.append("ResourceWarning")
    if isinstance(error, RuntimeWarning):
        found.append("RuntimeWarning")
    if isinstance(error, SyntaxWarning):
        found.append("SyntaxWarning")
    if isinstance(error, TimeoutError):
        found.append("TimeoutError")
    if isinstance(error, UnboundLocalError):
        found.append("UnboundLocalError")
    if isinstance(error, UnicodeError):
        found.append("UnicodeError")
    if isinstance(error, UnicodeWarning):
        found.append("UnicodeWarning")
    if isinstance(error, UserWarning):
        found.append("UserWarning")
    if isinstance(error, ZeroDivisionError):
        found.append("ZeroDivisionError")
    if isinstance(error, ArithmeticError):
        found.append("ArithmeticError")
    if isinstance(error, AssertionError):
        found.append("AssertionError")
    if isinstance(error, AttributeError):
        found.append("AttributeError")
    if isinstance(error, BufferError):
        found.append("BufferError")
    if isinstance(error, EOFError):
        found.append("EOFError")
    if isinstance(error, ImportError):
        found.append("ImportError")
    if isinstance(error, LookupError):
        found.append("LookupError")
    if isinstance(error, MemoryError):
        found.append("MemoryError")
    if isinstance(error, NameError):
        found.append("NameError")
    if isinstance(error, OSError):
        found.append("OSError")
    if isinstance(error, ReferenceError):
        found.append("ReferenceError")
    if isinstance(error, RuntimeError):
        found.append("RuntimeError")
    if isinstance(error, StopAsyncIteration):
        found.append("StopAsyncIteration")
    if isinstance(error, StopIteration):
        found.append("StopIteration")
    if isinstance(error, SyntaxError):
        found.append("SyntaxError")
    if isinstance(error, SystemError):
        found.append("SystemError")
    if isinstance(error, TypeError):
        found.append("TypeError")
    if isinstance(error, ValueError):
        found.append("ValueError")
    if isinstance(error, Warning):
        found.append("Warning")
    if isinstance(error, Exception):
        found.append("Exception")
    if isinstance(error, GeneratorExit):
        found.append("GeneratorExit")
    if isinstance(error, SystemExit):
        found.append("SystemExit")
    if isinstance(error, BaseException):
        found.append("BaseException")
    return found


def describe(name: str) -> str:
    try:
        fail(name)
    except BaseException as error:
        shown = f"{type(error).__name__} {error} {error!r} {error.args}"
        return f"{shown} {classes(error)}"
    return "nothing"


names = [
    "ArithmeticError",
    "AssertionError",
    "AttributeError",
    "BaseException",
    "BaseExceptionGroup",
    "BlockingIOError",
    "BrokenPipeError",
    "BufferError",
    "BytesWarning",
    "ChildProcessError",
    "ConnectionAbortedError",
    "ConnectionError",
    "ConnectionRefusedError",
    "ConnectionResetError",
    "DeprecationWarning",
    "EOFError",
    "EncodingWarning",
    "EnvironmentError",
    "Exception",
    "ExceptionGroup",
    "FileExistsError",
    "FileNotFoundError",
    "FloatingPointError",
    "FutureWarning",
    "GeneratorExit",
    "IOError",
    "ImportError",
    "ImportWarning",
    "IndentationError",
    "IndexError",
    "InterruptedError",
    "IsADirectoryError",
    "KeyError",
    "LookupError",
    "MemoryError",
    "ModuleNotFoundError",
    "NameError",
    "NotADirectoryError",
    "NotImplementedError",
    "OSError",
    "OverflowError",
    "PendingDeprecationWarning",
    "PermissionError",
    "ProcessLookupError",
    "ReferenceError",
    "ResourceWarning",
    "RuntimeError",
    "RuntimeWarning",
    "StopAsyncIteration",
    "StopIteration",
    "SyntaxError",
    "SyntaxWarning",
    "SystemError",
    "SystemExit",
    "TabError",
    "TimeoutError",
    "TypeError",
    "UnboundLocalError",
    "UnicodeDecodeError",
    "UnicodeEncodeError",
    "UnicodeError",
    "UnicodeWarning",
    "UserWarning",
    "ValueError",
    "Warning",
    "ZeroDivisionError",
]
for name in [*names, "other"]:
    print(name, catch(name), describe(name))
