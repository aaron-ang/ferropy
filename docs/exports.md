# Library exports

Ferropy can produce a Rust crate, a Python extension, or a C ABI shared library.
All three use the same `@ferropy.export` selection rules. Library builds reject
unsupported code through the strict gate; they do not use executable fallback.

## Rust libraries

Build a library when Rust code needs to call your Python. `ferropy build --lib
util.py` writes a Cargo crate to `.ferropy/util.lib/` that exports each
top-level function as a Rust function. Add the crate as
a path dependency, and if your project is a Cargo workspace, list `.ferropy` in
its `workspace.exclude`.

[Install the export markers](installation.md#python-export-markers) to run
the original source with CPython. The decorator returns the original callable
without compiling it. For `greetings.py`:

```python
import ferropy


def prefix() -> str:
    return "Hello, "


@ferropy.export
def greet(name: str) -> str:
    return prefix() + name
```

Build with `ferropy build --lib greetings.py` and add the generated crate:

```toml
[dependencies]
greetings = { path = ".ferropy/greetings.lib" }
```

Rust callers can use `greetings::greet("Ada".into())?`; `prefix` stays internal.

When any top-level function is marked, only marked functions get public Rust
wrappers. A marker can export a leading-underscore name. Without markers, the
existing convention exports every top-level function whose name does not start
with an underscore. Import aliases of the export marker are supported. Other
decorators remain subject to the strict gate.

## Python extensions

A Python extension is a compiled shared library that CPython imports as a module.
It runs inside an existing Python interpreter.

`ferropy build --python greetings.py` produces `greetings` with the target
interpreter's extension suffix. Import it normally with `from greetings import
greet`; the source file and the Python `ferropy` package are unnecessary at run
time. Export selection follows the same `@ferropy.export` rules as Rust libraries.
Use `-o` to choose an output file or directory, and `--debug` for a faster build.

The target interpreter must be installed. Ferropy discovers the Python
environment or a versioned interpreter on `PATH`. Set `PYO3_PYTHON` to choose an
executable explicitly, with `--python-version` selecting its release. Rebuild the
extension for another patch release or prerelease: its constants and exception
positions come from that interpreter's compiler. The extension uses the host
CPython and embeds no interpreter.
External `PYO3_CONFIG_FILE` overrides are rejected so the build configuration
cannot disagree with the selected interpreter.

This target strictly checks the module and compiles its top-level function
bodies, including private helpers. Module initialization runs as Python in a
private implementation namespace. Only selected functions become public;
their `__globals__` refers to that private namespace. Reassigning a public module
attribute changes the public binding without rebinding another function's
private global. Classes, first-party module imports and free-threaded CPython
are currently rejected. Other unsupported functions and signatures produce
strict-gate diagnostics. Wheel distribution is not included.

## C and C++ libraries

`ferropy build --c-abi finance.py` builds a native shared library and `finance.h`
in the current directory. Use `-o existing-directory` to choose their destination.
The library keeps its original platform filename so native linkers can locate it.
The C ABI uses the same export selection as `--lib`, requires native compilation,
and never includes CPython or an interpreter fallback.

The initial interface accepts builtin `float` and `bool` annotations on all
parameters and returns. They map to C `double` and `bool`; defaults still require
an argument from C. Names must use portable ASCII identifiers. Integer, string,
container, optional and ownership interfaces are not supported yet.

For `calculate_tax(amount: float) -> float` in `finance.py`, the header declares:

```c
uint32_t ferropy_finance_calculate_tax(
    double argument0,
    double *result,
    struct Ferropy_finance_Error *error
);
```

Status zero writes `result`. Other statuses leave it untouched: 1 reports a
Python exception, 2 a caught Rust panic, 3 an invalid
null output or error buffer, and 4 a return kind incompatible with the declared
ABI. Python permits a float-annotated function to return an integer or boolean;
Ferropy reports status 4 instead of coercing or narrowing that value. Function
side effects may already have happened when a call fails.

The optional error structure accepts a caller-owned UTF-8 buffer and its byte
capacity. Its `required` output gives the full message size including the final
NUL; shorter buffers receive a complete UTF-8 prefix and a NUL when capacity is
nonzero. The header documents pointer validity and disjointness requirements.
No runtime-owned value or allocation crosses the interface.

The first calling thread owns the module's state. Calls from another thread
return status 1, even after the owner exits. Keep the library loaded while
threads that called it remain alive. A future ownership interface can broaden
this restriction without exposing the current runtime representation.
