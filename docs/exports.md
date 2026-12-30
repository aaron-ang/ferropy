# Library exports

Ferropy can produce a Rust crate, a Python extension, or a C ABI shared library.
All three use the same `@ferropy.export` selection rules. Library builds reject
unsupported code through the strict gate; they do not use executable fallback.
The target flags are mutually exclusive. See [usage](usage.md) for output paths,
Python target selection and build profiles.

## Export selection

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

Every library build selects its exports in this order:

1. When any top-level function or class is marked, only marked ones.
2. Otherwise, when the module assigns one literal list or tuple of strings to
   `__all__`, the functions and classes that it names. The module must not
   use the name `__all__` anywhere else, even to read it: a read can pass the
   list to code that changes it, and a star import after the assignment can
   replace it.
   Any other use, such as `__all__ += [...]` or `print(__all__)`, is rejected.
3. Otherwise, every top-level function and class whose name does not start
   with an underscore.

A marker or `__all__` can export a leading-underscore name. Import aliases of the export marker are supported. `typing.final` and
`typing.override` run nothing. An `@overload` signature is skipped, and the
implementation after it runs and is what a library exports. Native code
[checks its results](differences.md#results-of-overloaded-functions-in-native-code).
Other decorators run when their `def` runs, as in CPython, on top-level
functions and methods that take no generator and return neither a generator nor
an `Iterable`; the strict gate rejects them on `async` functions, nested
functions, library exports and special methods.
A Python extension accepts no decorator on a top-level function but the export
marker, and only the decorators listed under [Python extensions](#python-extensions)
on a method.
Rust and C libraries do not export classes.

## Rust libraries

`ferropy build --lib greetings.py` writes a Cargo crate to
`.ferropy/greetings.lib/`. Add it as a path dependency:

```toml
[dependencies]
greetings = { path = ".ferropy/greetings.lib" }
```

If your project is a Cargo workspace, list `.ferropy` in its `workspace.exclude`.
Rust callers can use `greetings::greet("Ada")?`; `prefix` stays internal.

A function that raises returns a `greetings::rt::Error`, which other threads
can use. `class_name` names the exception's class, `kind` gives the built-in
class that it is or derives from, and `message` its text.

Parameters annotated `str` in Python accept `impl Into<String>`, so callers can pass string
slices or move owned strings. Converting a slice allocates a string; moving a
`String` does not copy its contents. This improves call syntax without changing
the implementation's ownership requirements. A `Callable` parameter accepts a
reference to a Rust closure. The parameter is the runtime's `Function` instead if
the function keeps it beyond the call, such as in a container or a returned
function, if it has a Python default, or if its type is `Callable[..., R]`.
Python defaults remain explicit arguments in Rust. Python function docstrings
appear in generated API documentation.

## Python extensions

A Python extension is a compiled shared library that CPython imports as a module.
It runs inside an existing Python interpreter.

`ferropy build --python greetings.py` produces `greetings` with the target
interpreter's extension suffix. Import it normally with `from greetings import
greet`; the source file and the Python `ferropy` package are unnecessary at run
time.

The target interpreter must be installed. Ferropy discovers the Python
environment or a versioned interpreter on `PATH`. Set `PYO3_PYTHON` to choose an
executable explicitly, with `--python-version` selecting its release. Rebuild the
extension for another patch release or prerelease: its constants and exception
positions come from that interpreter's compiler. The extension uses the host
CPython and embeds no interpreter.
External `PYO3_CONFIG_FILE` overrides are rejected so the build configuration
cannot disagree with the selected interpreter.

This target strictly checks the module and compiles its top-level function
bodies, including private helpers, and the methods of its top-level classes.
A method may also use `property` with its getter, setter and deleter,
`functools.cached_property`, `staticmethod`, `classmethod`,
`abc.abstractmethod`, `typing.final` and `typing.override`; other decorators
on a method are rejected.
Module initialization runs as Python in a private implementation namespace,
which also runs each class statement as Python. While it runs, `sys.modules`
holds that namespace under the module's name, and `typing.get_type_hints` on a
class with string annotations can fail for names that are not public.
On 3.11 and 3.12, a thread that imports the module while another thread is
initializing it can keep the private namespace instead of the public module, and
an import of a package beside one of its bundled submodules in another thread can
raise importlib's `_DeadlockError`. Import the module before starting threads.
Only selected functions and classes become public; the functions' `__globals__`
refer to that private namespace.
A name that an assignment or a `type` statement binds, such as `Alias = A`, is not
public.
Compiled functions and methods are not `types.FunctionType`, so
`inspect.isfunction` is false for them; each one's original function is its `__wrapped__`.
Reassigning a public module attribute changes the public binding without
rebinding another function's private global. Once anything is marked, an
unmarked class that a selected function returns stays private, so pickling its
instances fails. Classes in blocks, methods of classes nested in classes,
export markers on nested classes and free-threaded CPython are currently
rejected.

First-party modules that the entry imports, found from its import statements,
compile into the same file and keep their names: `from helpers import f` runs
`helpers` from the extension, in its own `__dict__`. A module that cannot
compile rejects the build. A module imported only by a computed name, such as
`importlib.import_module`, is not included. A sibling such as `helpers` cannot
be imported before the entry module unless its source is on disk, because the
extension serves it only after the entry's import starts. A source of the same
name in a directory earlier on `sys.path` wins over a bundled top-level module.
Otherwise the extension imported first supplies a module that two extensions
bundle, whatever the order of their directories. If a package extension is loaded
first, another extension's bundled submodules of that package see only its public
names. Importing the entry module back is rejected. `importlib.reload` of the
entry does not run it again. Inside a package entry, `from . import b` names a
submodule, and reading an attribute of the entry module object (`pkg.X`) is
rejected unless `X` is a submodule, because the public module has only public
names.

To build a package, pass its `__init__.py`: `ferropy build --python pkg/__init__.py`
writes `pkg/__init__<suffix>` in the current directory, or in the directory that
`-o` names, and leaves the other files in `pkg/` alone. This is CPython's layout for
a compiled package: `__file__` is the extension, `__path__` is its directory, and
data files belong beside it. When `pkg/` is also the source package, CPython prefers
the extension to `__init__.py`, and the bundled modules take precedence over their
sources, so changes to those sources need a rebuild. Submodules that the entry does
not import still load from `pkg/`. One that is imported after the entry has run is
bound on the public package only, so the entry's functions do not see it as a
global.

Without markers, a function or class that the entry imports from a bundled module
is public under its bound name when the entry's `__all__` lists that name, or,
without `__all__`, when the name does not start with an underscore. The public
module has no `__all__`, so `from pkg import *` takes its public names without a
leading underscore.
`pkgutil.iter_modules` lists no bundled modules. `python -m pkg` needs
`pkg/__main__.py` on disk, and `python -m pkg.core` runs the bundled source as Python, which needs the
`ferropy` package if that source imports the export marker. A bundled submodule of
a namespace package takes precedence over a source of the same name on `sys.path`.
Other unsupported functions and signatures produce strict-gate diagnostics.
Wheel distribution is not included.

## C and C++ libraries

`ferropy build --c-abi finance.py` builds a native shared library and `finance.h`
in the current directory. The library keeps its original platform filename so
native linkers can locate it.
The C ABI uses the same export selection as `--lib`, requires native compilation,
and never includes CPython or an interpreter fallback.

The initial interface accepts builtin annotations on all parameters and returns:

| Python annotation | C parameter | C result  |
| ----------------- | ----------- | --------- |
| `float`           | `double`    | `double`  |
| `bool`            | `bool`      | `bool`    |
| `int`             | `int64_t`   | `int64_t` |
| `str`             | `const char *` and `size_t` byte length | `struct Ferropy_<module>_String` buffer |
| `X \| None`       | `bool` flag, then `X`'s parameter | `bool *has_result`, then `X`'s result |

Names must use portable ASCII identifiers. Containers, class instances and other
runtime-owned values are not supported.

A `str` parameter is a UTF-8 pointer and byte length. The bytes need no NUL, and
embedded NULs are allowed. A null pointer is the empty string when its length is
zero, and status 3 otherwise. Invalid UTF-8 is status 3.
A `str` result is written to a caller-owned buffer.
When the buffer is too small, the function has already run, and calling it again
would repeat its side effects. The library therefore keeps the text for the calling
thread, and `take_string` copies it into a larger buffer without running Python.
The text is kept until it is taken or until that thread calls another exported
function. An optional `str` result is stored and kept the same way. A library
exports `take_string` only if one of its functions returns `str` or an optional
`str`:

```c
char small[4];
struct Ferropy_finance_String text = {small, sizeof small, 0};
struct Ferropy_finance_Error error = {NULL, 0, 0};
uint32_t status = ferropy_finance_text_identity("hello", 5, &text, &error);
if (status == FERROPY_FINANCE_BUFFER_TOO_SMALL) {
    text.buffer = malloc(text.required);
    text.capacity = text.required;
    status = ferropy_finance_take_string(&text, &error);
    /* On OK, text.buffer holds "hello" and a NUL. Free it when done. */
}
```

`X | None`, `None | X`, `Optional[X]` and `Union[X, None]` accept `X` of `bool`,
`float`, `int` or `str`, with `Optional` and `Union` from `typing`. An optional
argument is a `bool` flag followed by its value. A false flag means
`None`: the value, pointer and length are then ignored and not checked, so a null
pointer is accepted. With a true flag the `str` rules above apply, so a null
pointer with length zero is a present empty string, not `None`.
An optional result is a `bool *has_result` followed by the result pointer. Both
pointers must be non-null; a null one is status 3 before Python runs.
Status 0 with a false `*has_result` means `None` and leaves the result untouched.

A parameter with a default in Python has a `bool given_<name>` flag before its
other C parameters. A false flag makes the call use the default that Python
evaluated once, when it defined the function. The default keeps its Python value
and is not converted to a C type. The argument's other C parameters are then
ignored and not checked. An optional parameter whose default is
written as `None` has no `given_` flag, because a false `has_` flag already means
`None`. Any other
optional default has both flags: `given_` false uses the default, and `given_`
true with `has_` false passes `None`. Parameters without a default are required.
For `def f(x: int, n: int = 1, s: str | None = None) -> int` in a module `m`,
the header declares:

```c
uint32_t ferropy_m_f(int64_t x,
                     bool given_n,
                     int64_t n,
                     bool has_s,
                     const char *s,
                     size_t s_length,
                     int64_t *result,
                     struct Ferropy_m_Error *error);
```

For `calculate_tax(amount: float) -> float` in `finance.py`, the header declares:

```c
uint32_t ferropy_finance_calculate_tax(
    double amount,
    double *result,
    struct Ferropy_finance_Error *error
);
```

Status zero writes `result`, and `*has_result` for an optional result. Other
statuses leave both untouched, except that status 5 sets the string result's
`required` and makes `*has_result` true. Status 1 reports a Python exception,
2 a caught Rust panic, 3 an invalid null output or error buffer, an invalid
`str` argument, or `take_string` with no kept text, and 4 a result the declared C
type cannot represent exactly. Ferropy reports status 4 instead of coercing or
narrowing such a value: another kind, or an integer outside `int64_t`. Status 5
means a `str` result did not fit its buffer; Python ran and the text is kept.
Function side effects may already have happened when a call fails.

The optional error structure accepts a caller-owned UTF-8 buffer and its byte
capacity. Its `required` output gives the full message size including the final
NUL; shorter buffers receive a complete UTF-8 prefix and a NUL when capacity is
nonzero. The header documents pointer validity and disjointness requirements.
The library keeps no memory for the caller beyond a kept `str` result, which
`take_string` copies out.

The first calling thread owns the module's state. Calls from another thread
return status 1, even after the owner exits. Keep the library loaded while
threads that called it remain alive. A future ownership interface can broaden
this restriction without exposing the current runtime representation.
