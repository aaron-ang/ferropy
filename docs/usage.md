# Using Ferropy

The input can be a Python file or a package directory containing `__main__.py`.
`ferropy app.py` is shorthand for `ferropy build app.py`. If a file is named
like a subcommand, pass the subcommand explicitly (for example,
`ferropy build build`).

## Commands

| Command | Purpose |
| --- | --- |
| `ferropy build app.py` | Build an executable (default command). |
| `ferropy run app.py -- ARGS` | Build, run with arguments, and remove the temporary executable. |
| `ferropy check app.py` | Run strict-gate checks and write generated Rust without compiling. |
| `ferropy build --lib util.py` | Build a Rust library crate. |
| `ferropy build --python util.py` | Build an importable CPython extension. |
| `ferropy build --c-abi finance.py` | Build a native shared library and C header. |
| `ferropy build --strict app.py` | Fail instead of embedding CPython. |
| `ferropy clean` | Remove unused unpacked caches and leftover temporary binaries. |

Run `ferropy --help` for all flags.

## Output paths and generated Rust

By default, `build` writes the output to the current directory using the input's
name. `-o PATH` chooses an output file or existing directory. `--lib` writes its
Cargo crate beside the input under `.ferropy/<name>.lib/` and cannot be combined
with `-o`.

Ferropy keeps the generated Cargo package in `.ferropy/` beside the input so you
can inspect the emitted Rust. `ferropy check` writes this package when accepted;
use `ferropy check --dump-types app.py` to inspect inferred expression types.

See [exports](exports.md) for library targets and
[distribution](distribution.md) for deploying executables.

## Native support and fallback

By default, `ferropy build` and `ferropy run` compile supported typed functions
natively and embed CPython for everything else. The first fallback build
downloads CPython for the target release. Pass `--strict` to fail instead of
embedding CPython; library builds are always strict.

Fallback builds print a warning counting which functions, methods, and module
bodies still run from source. Run `ferropy check app.py` (with the same
`--include` flags, if any) to see the exact reason each construct fell back.

### Requiring native code

Decorate a top-level function or method with `@ferropy.native` when it must
compile natively. A fallback build fails with the rejection reason if a marked
function would fall back to source. See
[fibonacci.py](../examples/native/fibonacci.py) for an example.

- `@ferropy.native` is rejected on classes, nested or block-local functions,
  functions with other decorators, and dynamic decorator expressions.
- To run the decorated source directly under CPython,
  [install the `ferropy` Python package](installation.md#the-ferropy-python-package).
  The decorator returns the original function unchanged.
- On Python 3.11 and free-threaded targets, fallback builds run from source and
  print a warning counting marked functions.

### Writing native-friendly Python

Ferropy relies on ty's static types rather than guessing types at run time. A
few habits keep code inside the native subset:

- **Narrow into a local variable:** A call or mutation can invalidate type
  narrowing on a container element or object attribute. Copy it to a local
  variable before checking and using it:

  ```python
  following = self.next
  if following is not None:
      print(following.value)
  ```

- **Type `Any` values before use:** Values typed as `Any` (such as dynamic
  `getattr(obj, name)`) can be assigned, printed, compared with `None`, or
  tested with `isinstance`/`callable`. Narrow them with `isinstance` or an
  explicit annotation (`size: int = value`) before other operations.
- **Avoid `# type: ignore` on value types:** Strict mode rejects suppressed type
  errors that leave native code without proven types.
- **Use `ferropy check` for construct limits:** Support for features like
  `@dataclass` and `enum.Enum` is growing; `ferropy check` reports any
  unsupported option directly. Open an issue with a small example if you need a
  construct compiled.

See [why Ferropy embeds CPython](fallback.md) and
[known differences](differences.md) for the execution model and compatibility
details.

## Python target

Ferropy selects the target Python release in this order:

1. `--python-version` (for example, `ferropy build --python-version 3.13 app.py`).
2. Inline script `requires-python` metadata.
3. The nearest `ty.toml` or `pyproject.toml` Python version or `requires-python`
   lower bound.
4. The active Python environment, `.venv`, or an interpreter on `PATH`.
5. ty's default release.

Pass a `t` suffix (such as `--python-version 3.14t`, available from 3.14) to
target free-threaded CPython. Free-threaded targets currently run from source.

## Build profile

Native executable and library builds use Cargo's release profile by default.
Pass `--debug` for Cargo's dev profile.

## Cache and cleanup

Ferropy caches downloaded interpreters and unpacked fallback programs under
`ferropy/` in the user cache directory (`~/.cache` on Linux/macOS,
`%LOCALAPPDATA%` on Windows), or in `FERROPY_CACHE_DIR`:

- `python/` — downloaded CPython archives (place `python/<name>.tar.zst` here
  for offline builds).
- `run/<hash>/` and `stdlib/<hash>/` — unpacked programs and shared standard
  libraries created on first run.
- `tmp/` — temporary executables from `ferropy run`.

Cargo build artifacts live in `CARGO_TARGET_DIR`, or `ferropy/target/` under the
default user cache directory.

Run `ferropy clean` to remove unused `run/`, `stdlib/`, and `tmp/` entries while
keeping downloaded interpreters and Cargo build artifacts.
