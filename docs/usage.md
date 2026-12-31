# Using Ferropy

The input can be a Python file or a package directory containing `__main__.py`.
`ferropy app.py` is shorthand for `ferropy build app.py`. For a file whose name
is a subcommand, use the explicit form, such as `ferropy build build`.

## Commands

| Command | Purpose |
| --- | --- |
| `ferropy build app.py` | Build an executable; this is the default command. |
| `ferropy run app.py -- ARGS` | Build and run with arguments. |
| `ferropy check app.py` | Report diagnostics and write the Cargo package without compiling. |
| `ferropy build --lib util.py` | Build a Rust library crate. |
| `ferropy build --python util.py` | Build an importable CPython extension. |
| `ferropy build --c-abi finance.py` | Build a native shared library and C header. |
| `ferropy build --strict app.py` | Fail if the program needs CPython. |
| `ferropy clean` | Remove unused files from the cache. |

`run` builds and runs a temporary executable, then removes it and its companion
libraries. `build` keeps the output. Arguments after `--` go to the program.
If Ferropy is killed first, a later run or `ferropy clean` removes the temporary
copy once the program exits. Build caches remain available for reuse.

## Output paths

By default, `build` writes the executable to the current directory using the
input's name. `-o PATH` chooses an output file or an existing directory for the
executable or library and any companion files.
`--lib` writes its Cargo crate beside the input under `.ferropy/<name>.lib/`
and cannot be combined with `-o`.

Run `ferropy --help` for every option. See [exports](exports.md) for library
targets and [distribution](distribution.md) for deploying an executable.

## Generated Rust

Ferropy keeps the generated Cargo package in `.ferropy/` next to the input,
so you can read the Rust it emits.

`check` reports the strict gate's diagnostics and writes the generated Cargo
package when accepted. It does not compile it. A rejected check writes no
partial Rust output. Use `ferropy check --dump-types app.py` to inspect expression
types instead.

## Native support and fallback

Run `ferropy check app.py` to see which constructs Ferropy cannot compile
to Rust yet. By default, `ferropy build` and `ferropy run` embed CPython
when the program fails this check. The first such build downloads CPython
for the target release. Pass `--strict` to either command to fail instead.
Library builds always use strict mode.

The build warning counts the parts of the program that run from source: each
top-level function, each method of a top-level class and each module's other
top-level code. It covers the program's own modules, including those that only
[`--include`](differences.md#installed-packages) or a doctest example names,
whose supported, typed functions run natively too. Installed and standard
library modules do not count, nor do doctest modules that do not parse.
Pass `check` the same `--include` flags as the build to see why each part runs
from source, as the warning suggests. Like the build, it may then download
CPython. Without the flag, `check` follows only `import` statements.

### Requiring native code

Mark a function with `@ferropy.native` when it must run as native code. A
fallback build fails when a marked function would run from source, and the
error gives the reason. `ferropy check` reports the same errors.

[fibonacci.py](../examples/native/fibonacci.py) marks its two functions.

The marker is allowed on top-level functions and on methods of top-level
classes, the parts of a program that can run natively. Every build rejects the
marker in these places:

- On a class.
- On a nested function, or on a function defined in a block.
- With another decorator on the same function.
- As the value of an expression other than a name or an attribute, such as
  `mark = native if fast else native` followed by `@mark`.

Strict builds and library builds already require native code, so the marker
changes nothing there. It does not select library exports; see
[library exports](exports.md#export-selection).

On Python 3.11 and on free-threaded targets, a fallback build runs every
function from source. There the build succeeds and prints a warning that
counts the marked functions.

To run the original source with CPython,
[install the `ferropy` package](installation.md#the-ferropy-python-package).
The decorator returns the original function unchanged.

Native boolean parameters and returns require a proven boolean value. A read
from tagged container storage may lack that proof, even with a `bool` annotation.
Ferropy rejects an implicit conversion in strict mode and uses CPython otherwise.
Python annotations do not convert values to booleans.

A type check on a list or dict item can become stale if the container changes.
When an operation needs the narrowed kind, read the item into a local variable
and check that variable. Strict mode can reject a second read whose kind it
cannot prove.

The same holds for an object's attribute, whether a check or an assignment gave
its type: after `self.next = node` or `if self.next is not None:`, a call can
change `self.next`. Strict mode rejects a read that needs the narrower type. This
includes an attribute that holds a class, or a function whose return type is
narrower than the attribute declares. Read the attribute into a local variable
first, and check and use that variable:

```python
following = self.next
if following is not None:
    print(following.value)
```

A test that combines such an attribute or item with another one, as in
`if self.done or self.name is None: ...`, can give that one a wrong type too.
Where the stale type would make ty skip code that can run or give a variable a
wrong type, as in `self.done = False; self.run(); if self.done: ...`, Ferropy
rejects the test in strict mode. To avoid that, read the value through a function
or method. Without strict mode, rejected code behaves as in CPython.

A type checker takes an object to have every attribute that its class assigns
anywhere. It finds that code after `if not hasattr(self, "cache"):` never runs if
another method assigns `self.cache`, so Ferropy rejects such a test in strict
mode. Set the attribute in `__init__` instead, for example to `None`. `hasattr`
works in a test for an attribute that the class does not declare, and for one
that every object has.

Native code relies on the declared types, so strict mode rejects a type error that
a comment such as `# type: ignore` or `# ty: ignore` hides. It allows the comment
where the operation can only raise `TypeError`, such as `len` of an `int`.

Strict mode also rejects `setattr` and `delattr` as values, as in
`map(delattr, points, names)`. Call them directly, for example in a loop.

A value of type `Any`, such as the result of `getattr(point, name)`, has a type
only when the program runs. Strict mode lets code assign it to a variable, print
it, compare it with `None`, test it with `isinstance` or `callable`, and pass it
where the parameter is annotated. Give it a type before any other use, with a
test or an annotation:

```python
value = getattr(point, name)
if isinstance(value, int):
    print(value + 1)
size: int = value
```

The annotation makes native code [check the
value](differences.md#values-of-type-any-in-native-code). Strict mode rejects
`getattr` with a literal name: write `point.x` instead.

Native code supports `@dataclass` with every option except `match_args=False` and
`weakref_slot=True`. It supports `field()` with `default`, `default_factory` and
`kw_only`, and with `init`, `repr` and `compare` set to `True`. Strict mode rejects
any other argument of `field()`, dataclasses that have a base class or subclasses,
and functions such as `asdict` and `replace`. It also rejects code that would
raise `FrozenInstanceError` or that reads a field through a class with
`slots=True`. In a frozen class, set a field with
`object.__setattr__(self, "name", value)`. To describe a class that has no
docstring, `dataclass` calls the `__repr__` of each default. Strict mode therefore
rejects a default whose `__repr__` runs code of the program unless the class has a
docstring.

Native code supports classes whose only base is `enum.Enum`, with members given by
literals, tuples of literals and `auto()`, and `unique`. Such a class can have
methods, and code can call it with a value, subscript it with a name, iterate over
it and match its members. Strict mode rejects the other classes of `enum`, such as
`IntEnum`, `StrEnum` and `Flag`, and `__members__`. It also rejects `auto()` after a
member with another value, aliases that ty does not recognize, such as `1` and
`True` or a repeated `None`, float or tuple, and `value in Color` unless ty types
the value as a member. In a program that calls such a class through a variable, a
call through any variable that could hold it, such as a `Callable`, can pass only one
positional argument.

Open an issue with a small example if you need a construct compiled.

[Why Ferropy embeds CPython](fallback.md) explains the execution model.
[Known differences](differences.md) describes the current compatibility limits.

## Python target

Ferropy selects the target Python release in this order:

1. An explicit `--python-version`.
2. Inline script `requires-python` metadata.
3. The nearest project's Python version setting in `ty.toml` or
   `pyproject.toml`, then its `requires-python` lower bound.
4. The discovered Python environment: an activated environment, the project's
   `.venv`, or an interpreter on `PATH`.
5. ty's default when no release is found.

For example:

```sh
ferropy build --python-version 3.13 app.py
```

A fallback binary runs on the free-threaded build of CPython, without the
GIL, when `--python-version` names one, as in `--python-version 3.14t`, or
when the program's Python environment is the free-threaded build of the
release it targets. Windows environments do not show their build, so there the
`t` suffix selects it. Free-threaded builds start at 3.14t.

Free-threaded targets currently run every function from source. See
[How a fallback build differs from CPython](differences.md).

## Build profile

Native executable and library compilation uses Cargo's release profile by
default. `--debug` selects its dev profile. Mixed programs currently build their
generated native crate in release even with this flag. The shared source-only
interpreter host is also built in release.

## Cache and cleanup

Ferropy stores downloaded interpreters and extracted programs in `ferropy/`
under the user cache directory (`~/.cache` on Linux and macOS,
`%LOCALAPPDATA%` on Windows), or in `FERROPY_CACHE_DIR`.
A binary resolves a relative `FERROPY_CACHE_DIR` at startup. Its
`multiprocessing` workers reuse that directory even after `os.chdir()`. Since
Python 3.13, the shell that IDLE starts does not, so a program that runs IDLE
after a change of directory needs an absolute path.
Builds download each CPython once into `python/`; put an archive at
`python/<name>.tar.zst` to build offline. A binary's first run unpacks its program and
packages into `run/<hash>/`. Binaries with the same standard library share
one copy under `stdlib/<hash>/`. Each binary can restore either directory
from its embedded archives. `ferropy run` copies the binary it runs into
`tmp/`.

Cargo build artifacts use `CARGO_TARGET_DIR`, or `ferropy/target/` under the
default user cache directory. `FERROPY_CACHE_DIR` does not relocate them.

Run `ferropy clean` to remove unused unpacked programs and standard libraries,
and the copies in `tmp/` that killed runs left behind. It skips entries in use
and keeps downloaded interpreters, Cargo build artifacts and the lock files
that coordinate access to `run/` and `stdlib/`. Directories from
older binaries that cannot signal active use are left alone.
