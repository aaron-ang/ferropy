# Library exports

Ferropy can compile a Python module into a Rust crate (`--lib`), a CPython
extension (`--python`), or a C ABI shared library (`--c-abi`). Library builds
always use strict mode (no embedded CPython fallback) and the three flags are
mutually exclusive. See [usage](usage.md) for output paths, Python target
selection, and build profiles.

## Export selection

Every library target selects exports in this order:

1. If the module assigns a literal list or tuple of strings to `__all__`, those
   functions and classes are exported (including leading-underscore names).
   `__all__` may not be read or mutated elsewhere in the module.
2. Otherwise, every top-level function and class whose name does not start with
   an underscore is exported.

```python
__all__ = ["_version", "greet"]


def prefix() -> str:
    return "Hello, "


def _version() -> int:
    return 1


def greet(name: str) -> str:
    return prefix() + name
```

`@ferropy.native` does not affect export selection. `@overload` signatures are
used for typing and the implementation is exported (native code
[checks its return type](differences.md#runtime-type-checks)). Rust and C
libraries do not export classes.

## Rust libraries

`ferropy build --lib greetings.py` writes a Cargo crate to
`.ferropy/greetings.lib/`. Add it as a path dependency (and add `.ferropy` to
`workspace.exclude` if your project is a Cargo workspace):

```toml
[dependencies]
greetings = { path = ".ferropy/greetings.lib" }
```

- Fallible functions return `greetings::rt::Error` (`Send + Sync`), exposing
  `class_name`, `kind`, and `message`.
- `str` parameters accept `impl Into<String>`. `Callable` parameters accept a
  Rust closure reference unless the function retains the callable, gives it a
  default, or types it as `Callable[..., R]`, in which case it takes the
  runtime's `Function`.
- Python default values remain explicit parameters in Rust. Python docstrings
  become Rust doc comments.

## Python extensions

`ferropy build --python greetings.py` compiles a shared library that an existing
CPython interpreter imports normally (`from greetings import greet`). The source
file and the `ferropy` Python package are not needed at run time.

- **Interpreter selection:** The target CPython must be installed. Set
  `PYO3_PYTHON` (with `--python-version` matching its release) to pick a
  specific interpreter. Rebuild the extension when changing Python patch
  releases.
- **Packages and local imports:** Pass `pkg/__init__.py` to build a compiled
  package (`pkg/__init__<suffix>`). First-party modules imported by the entry
  are bundled into the same extension.
- **Supported constructs:** Top-level functions and methods of top-level classes
  compile natively. Methods support `property`, `functools.cached_property`,
  `staticmethod`, `classmethod`, `abc.abstractmethod`, `typing.final`, and
  `typing.override`.
- **Key caveats:**
  - Module initialization and class definitions run in a private namespace;
    compiled functions are not `types.FunctionType` (the original function is on
    `__wrapped__`).
  - Only exported functions and classes are public; module-level aliases
    (`Alias = A`) stay private.
  - Free-threaded CPython and wheel packaging are not supported yet.

## C and C++ libraries

`ferropy build --c-abi finance.py` writes a native shared library and matching
`finance.h` header. All exported parameters and return types must use portable
ASCII names and the built-in scalar types below:

| Python annotation | C parameter | C result |
| --- | --- | --- |
| `float` | `double` | `double` |
| `bool` | `bool` | `bool` |
| `int` | `int64_t` | `int64_t` |
| `str` | `const char *`, `size_t` UTF-8 length | `struct Ferropy_<module>_String` buffer |
| `X \| None` | `bool has_<name>`, then `X` | `bool *has_result`, then `X` |

Parameters with Python defaults add a leading `bool given_<name>` flag (omitted
when the default is `None` on an optional parameter).

For `calculate_tax(amount: float) -> float` in `finance.py`, `finance.h`
declares:

```c
uint32_t ferropy_finance_calculate_tax(
    double amount,
    double *result,
    struct Ferropy_finance_Error *error
);
```

- **Status codes:** Every function returns a `uint32_t` status: `0` on success,
  `1` on a Python exception, `2` on a caught Rust panic, `3` on invalid
  arguments/pointers/UTF-8, `4` when a result cannot fit the C type (such as an
  `int` outside `int64_t`), and `5` when a `str` output buffer is too small.
- **String outputs:** When a call returns status `5`, the function has already
  run and the library holds the UTF-8 result for the calling thread. Allocate
  `text.required` bytes into `text.buffer`, set `text.capacity`, and call
  `ferropy_<module>_take_string(&text, &error)` to retrieve it without
  re-running Python.
- **Error buffers and threading:** Pass an optional caller-owned
  `Ferropy_<module>_Error` buffer for diagnostic messages. The first calling
  thread owns module state; calls from other threads return status `1`.

See the generated `<module>.h` header for exact pointer validity, nullability,
and flag rules.
