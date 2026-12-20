# Why Ferropy embeds CPython

Ferropy compiles what it can prove to Rust and runs the rest in an embedded
CPython. The embedded interpreter is there for coverage, not speed: typed code
runs faster as native code than it does in CPython. Many programs, though,
contain code that cannot be translated to Rust without rewriting CPython
itself.

## C extensions have no Python source

Packages such as numpy, pandas and OpenCV, and much of the standard library
(`math`, `_json`, `_socket`, `_ssl`, `_decimal`, `_pickle` and others), are
compiled C, C++ or Cython written against CPython's C API. Running them
requires that API: CPython's object layout, reference counting, the global
interpreter lock, exception state and type slots. Emulating it is a large
project of its own, as PyPy's `cpyext` layer shows. An embedded CPython
provides it exactly.

## Much Python cannot be typed precisely enough

Ferropy compiles a construct only when ty proves the types it relies on. The
strict gate rejects anything else, and by default that code runs on CPython
instead of emulating CPython's behavior in Rust. Much library code is untyped
or loosely typed, and relies on `getattr`, `**kwargs`, metaclasses,
descriptors, `__getattr__`, monkeypatching, `eval`, `exec` and `importlib`.
The types in such code are known only at run time.

A function with an unannotated parameter or return is a typical case. The
strict gate rejects the missing annotation, so the whole function runs on
CPython while the typed functions beside it run natively.

## Translating untyped code means rebuilding CPython

Where types are unknown, every `a + b`, attribute read and call must become a
generic operation: look up the type, find the slot, dispatch, box the result.
That is a Python virtual machine. To match CPython exactly, it must also
reproduce dictionary order, small-integer caching, error messages,
tracebacks, finalizer timing, reference-counting behavior and threading.

Ferropy grows its native runtime toward that one construct at a time. Each
construct moves from the embedded interpreter to native code once it matches
CPython in a differential test on every supported release.

## Untyped native code would not be much faster

The speedup comes from types. A proven `int` is stored inline as a machine
integer while its value fits, and an operation on proven types calls the
right implementation directly, without looking up types or dispatching
through slots. Generic code that still pays for dynamic dispatch would gain
little over CPython, whose adaptive interpreter has specialized hot
operations at run time since 3.11.

## What the fallback buys

With the fallback, programs that use any part of the language or any
installed package can build, with the limits listed in
[How a fallback build differs from CPython](differences.md). On Python
3.12 and later, except on free-threaded builds, each function that ty fully
types runs as native code on CPython's objects. Native coverage grows as
Ferropy compiles more of the language and more of the standard library.
Well-typed pure-Python dependencies could compile natively too, as mypyc
compiles typed packages. Untyped and C-backed dependencies stay on CPython.

Pass `--strict` to `ferropy build` or `ferropy run` to fail instead of
embedding CPython.
