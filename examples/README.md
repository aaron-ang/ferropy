# Example workflows

Commands use a POSIX shell on Linux or macOS, starting at the repository root.
You need Rust and platform C build tools; see [installation](../docs/installation.md).
The Python extension workflow also needs a supported, GIL-enabled CPython.

Build a local CLI:

```sh
cargo build --locked -p ferropy --bin ferropy
cp target/debug/ferropy ./ferropy
export PYO3_PYTHON="$(command -v python3)"
export PYTHON_VERSION="$("$PYO3_PYTHON" -c 'import sys; print(f"{sys.version_info.major}.{sys.version_info.minor}")')"
```

Commands use `--debug` for shorter builds. Omit it for optimized programs. The
first fallback build can download CPython. Set `PYO3_PYTHON` to another interpreter
and rerun the `PYTHON_VERSION` assignment to select its release. Native executable,
Rust and C builds do not need an installed Python; they can use an explicit
`--python-version` instead of the interpreter-selection commands above.

## Native executable

[Fibonacci](native/fibonacci.py) uses typed functions, lists, loops and integers
larger than 64 bits. Strict mode requires native compilation:

```sh
./ferropy run --debug --strict --python-version "$PYTHON_VERSION" examples/native/fibonacci.py
```

To keep the executable:

```sh
mkdir -p target/examples/native
./ferropy build --debug --strict --python-version "$PYTHON_VERSION" \
  -o target/examples/native/fibonacci examples/native/fibonacci.py
./target/examples/native/fibonacci
```

The program prints the first twelve Fibonacci numbers, their total (`232`), and
an integer too large for `i64`.

## Executable with fallback

[The report](fallback/report.py) combines a typed function with an unannotated
helper and the standard library. Arguments after `--` reach the program:

```sh
./ferropy run --debug --python-version "$PYTHON_VERSION" examples/fallback/report.py -- hello world
```

It prints JSON containing the arguments and squares from `0` through `25`.

## Rust library

All three library workflows share [finance.py](library/finance.py). Its public
functions are exported without decorators. Build a Rust crate, then run the
[Rust caller](rust-library/src/main.rs):

```sh
./ferropy build --lib --debug --python-version "$PYTHON_VERSION" examples/library/finance.py
cargo run --manifest-path examples/rust-library/Cargo.toml \
  --target-dir target/examples/rust-client
```

## Python extension

Build an importable extension and run the [Python caller](python-extension/caller.py)
with the matching interpreter:

```sh
mkdir -p target/examples/python-extension
./ferropy build --python --debug --python-version "$PYTHON_VERSION" \
  -o target/examples/python-extension examples/library/finance.py
PYTHONPATH=target/examples/python-extension \
  "$PYO3_PYTHON" examples/python-extension/caller.py
```

The caller imports the compiled module from the output directory. To run the
same caller against the original Python module:

```sh
PYTHONPATH=examples/library "$PYO3_PYTHON" examples/python-extension/caller.py
```

## C ABI library

Build a shared library and its header, then compile the [C caller](c-abi/caller.c).
The following commands use a Linux C compiler:

```sh
mkdir -p target/examples/c-abi
./ferropy build --c-abi --debug --python-version "$PYTHON_VERSION" \
  -o target/examples/c-abi examples/library/finance.py
cc -std=c11 -Wall -Wextra -Werror examples/c-abi/caller.c \
  -I target/examples/c-abi -L target/examples/c-abi -lfinance \
  -Wl,-rpath,'$ORIGIN' -o target/examples/c-abi/caller
./target/examples/c-abi/caller
```

On macOS, replace `-Wl,-rpath,'$ORIGIN'` with `-Wl,-rpath,@loader_path`. On Windows,
link the generated import library with the platform C compiler and keep the DLL
beside the caller.

Each library caller prints:

```text
Tax: 25.0
Eligible: yes
```

Python callers can omit the default tax rate; Rust and C callers supply every
argument. The C example uses `float` and `bool`, the supported C ABI boundary types.
Generated Cargo packages stay beside the source under `.ferropy/`; executables,
extensions and C build products go under `target/examples/`.
