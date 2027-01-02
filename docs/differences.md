# Known differences from CPython

Native code matches what the Python documentation guarantees. A fallback binary
runs unsupported code in an embedded CPython, so most behavior matches
`python app.py`. This page summarizes the intentional and structural differences
between Ferropy and CPython.

## Error messages and tracebacks

Native code raises the same exception types as CPython at the same points, with
one consistent message wording across all supported Python releases. Messages
keep identifying details (such as a missing key or argument name), but omit
"did you mean" suggestions and import file paths.

Uncaught exceptions in native code print only the final exception line (for
example, `ValueError: text`), without source lines or chained `__cause__` /
`__context__` tracebacks. Exception groups print the header followed by indented
lines for nested exceptions. Exit statuses match CPython.

- Unawaited coroutine and unhandled `asyncio` task errors print CPython's
  message to `stderr` without source locations and are not controlled by
  `warnings` or `logging`.
- Functions, methods, generators, coroutines, built-in iterators, and `asyncio`
  futures format without memory addresses (for example, `<function name>`,
  `<generator object>`, `<Task pending>`).

## Memory, lifetimes, and recursion

Native code uses reference counting without a cycle collector:

- Reference cycles (including closures or generators that reference themselves)
  are not freed.
- `__del__` and generator/coroutine finalization can run earlier than in CPython
  (after a local's last use or when an iterator ends) and may not run for
  objects still held by module globals at program exit.
- In standalone native builds (without embedded CPython), there is no Python
  recursion limit: unbounded recursion overflows the OS stack and aborts the
  process rather than raising `RecursionError`.
- `except`, `finally`, and `with` exits do not run on stack overflow, OS
  out-of-memory, Ctrl-C, or broken `stdout` output. (Oversized sequence
  repetitions still raise `MemoryError`.)

## Runtime type checks

Where static typing cannot prove a value's runtime type, native code checks it
at the boundary and raises `TypeError` immediately instead of waiting for a
later operation to fail:

- Assigning, passing, or returning a value of type `Any` to a concrete annotated
  type (other than `Any` or `object`).
- Calling through `Callable[..., R]`, returning from an `@overload` function,
  or calling `setattr` on a typed attribute.
- Reading `StopIteration.value` into an annotated variable or sending `None`
  into a generator whose send type excludes `None`.

These checks verify the outer type (with `int` accepted for `float`, and both
for `complex`) rather than deeply validating every container element or
`Literal` bound.

## Modern CPython and unspecified behavior

- **Modern CPython semantics on every target:** Native code follows current
  CPython behavior (3.14/3.15) across all target versions—for example, Unicode
  18 string tables, `list.index` without calling `__repr__`, early-exit
  `set.issubset`, multi-base exception MRO, `ExceptionGroup` `repr`,
  `asyncio.gather` requiring a running loop, and closing async generators when
  an awaiting coroutine closes.
- **UTF-8 and surrogates:** Strings cannot hold lone surrogates (operations like
  `chr` or `sys.argv` decoding raise `ValueError` instead). `input()` decodes
  each line as UTF-8 without terminal line editing.
- **Assertions:** `assert` is always enabled and `__debug__` is always `True`
  (`PYTHONOPTIMIZE` is ignored).
- **Unspecified Python behavior:** Where the Python language reference leaves
  details unspecified—such as `dict`/`set` mutation detection timing during
  iteration, hash-collision `__eq__` call order, `sorted`/`min`/`max` `__lt__`
  call counts, `__length_hint__` calls, nested `and`/`or` `__bool__` calls, and
  last-digit `math` rounding—native code uses its fastest valid behavior and may
  differ from CPython.

## Fallback binaries and native functions

A fallback binary runs from an isolated unpacked cache rather than the host's
Python installation:

- `sys.argv[0]` and `sys.executable` point to the binary; `sys.path[0]` points
  to the unpacked `program/` directory, and the working directory is not on
  `sys.path`. Each `sys.path` entry with bundled packages, such as
  `site-packages`, becomes a directory of its own after the standard library.
- `PYTHONHOME`, `PYTHONPLATLIBDIR`, `PYTHONPATH`, and user site-packages are
  ignored. Other interpreter flags (such as `PYTHONWARNINGS`, `PYTHONUTF8`,
  `PYTHONDONTWRITEBYTECODE`) follow CPython.
- The bundled standard library omits `test`. Tcl/Tk (`tkinter`, `turtle`,
  `idlelib`) is included only when imported (directly or transitively) or named
  with `--include`.
- Dynamic imports (such as `importlib.import_module` or entry points) are not
  detected statically; pass `--include <module>` to bundle them. See
  [distribution](distribution.md#bundled-packages) for package bundling rules.
- Native functions inside a mixed binary run without pushing a Python frame.
  Functions that inspect frames (`locals`, `eval`, `sys._getframe`, `logging`)
  stay on CPython, and callees of a native function do not see it on the Python
  call stack.
- Free-threaded targets currently run all functions from source.
- Source-only fallback hosts are stripped, so host panics omit Rust symbols
  (Python tracebacks are unaffected).

## Module paths in Python extensions

Modules compiled into a `--python` extension report their project-relative path
(such as `pkg/core.py`) in tracebacks, warnings, and `co_filename`, rather than
the shared library's path (`__file__`). Source lines are populated via
`linecache`.
