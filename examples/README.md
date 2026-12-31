# Example workflows

Commands use a POSIX shell on Linux or macOS, starting at the repository root.
You need Rust and platform C build tools; see [installation](../docs/installation.md).
The Python extension workflow also needs a supported, GIL-enabled CPython.

Build a local CLI:

```sh
cargo build --locked -p ferropy --bin ferropy
cp target/debug/ferropy ./ferropy
```

Ferropy selects the Python release from script metadata, project settings, or
the discovered Python environment. Use `--python-version` to override it.
Native builds use release mode by default; `--debug` selects the development
profile. `-o` chooses an output file or an existing directory; it is unavailable
with `--lib`.
See [Python targets and build profiles](../docs/usage.md#python-target).

## Native executable

`run` builds a temporary executable and removes it after execution. Add
`--strict` to reject code that needs CPython:

```sh
./ferropy run --strict examples/native/fibonacci.py
```

`build` keeps the executable. By default, it writes to the current directory
using the input's name:

```sh
mkdir -p target/examples/native
./ferropy build --strict examples/native/fibonacci.py -o target/examples/native/fibonacci

./target/examples/native/fibonacci
```

Without `--strict`, the `@native` marks on `fibonacci` and `total` still
require those two functions to run natively; the build fails if either needs
CPython. The rest of the program may run in embedded CPython. See
[requiring native code](../docs/usage.md#requiring-native-code):

```sh
./ferropy run examples/native/fibonacci.py
```

To run the original source with CPython, put the checkout's `ferropy` package
on `PYTHONPATH`:

```sh
PYTHONPATH=crates/ferropy/python python3 examples/native/fibonacci.py
```

## Executable with fallback

Without `--strict`, unsupported code runs in embedded CPython. The first such
build can download CPython. Arguments after `--` go to the program:

```sh
./ferropy run examples/fallback/report.py -- hello world
```

## Rust library

The library workflows share [finance.py](library/finance.py). All three
interfaces export its top-level functions whose names do not start with an
underscore.

`--lib` builds a Rust crate for other crates to depend on. It always uses strict
mode and writes to `.ferropy/<name>.lib/` beside the input:

```sh
./ferropy build --lib examples/library/finance.py

cargo run --manifest-path examples/rust-library/Cargo.toml \
  --target-dir target/examples/rust-client
```

## Python extension

`--python` builds a module imported by an existing CPython interpreter. It does
not bundle an interpreter. `PYTHONPATH` lets the caller find the output directory:

```sh
mkdir -p target/examples/python-extension
./ferropy build --python examples/library/finance.py -o target/examples/python-extension

PYTHONPATH=target/examples/python-extension \
  python3 examples/python-extension/caller.py
```

These commands assume Ferropy discovers your `python3` environment. If project
settings select another release, use its interpreter instead of `python3`.
To run the original source, also put the checkout's `ferropy` package on
`PYTHONPATH`. The compiled extension does not need it:

```sh
PYTHONPATH=examples/library:crates/ferropy/python python3 examples/python-extension/caller.py
```

## C ABI library

`--c-abi` builds a native shared library and C header. The following commands
use a Linux C compiler:

```sh
mkdir -p target/examples/c-abi
./ferropy build --c-abi examples/library/finance.py -o target/examples/c-abi

cc -std=c11 examples/c-abi/caller.c \
  -I target/examples/c-abi -L target/examples/c-abi -lfinance \
  -Wl,-rpath,'$ORIGIN' -o target/examples/c-abi/caller
./target/examples/c-abi/caller
```

`-I` locates the header; `-L` and `-lfinance` locate and link the library.
The rpath option finds the shared library beside the executable when it runs.
On macOS, replace `-Wl,-rpath,'$ORIGIN'` with `-Wl,-rpath,@loader_path`.
On Windows, link the generated import library and keep the DLL beside the caller.

The library flags `--lib`, `--python` and `--c-abi` are mutually exclusive and
reject unsupported inputs instead of producing fallback executables. See
[library interfaces](../docs/exports.md) for export selection and supported types.
Generated Cargo packages stay beside the source under `.ferropy/`; the commands
above place executables, extensions and C build products under `target/examples/`.
