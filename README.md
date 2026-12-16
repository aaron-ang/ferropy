# Ferropy

[![CI](https://github.com/aaron-ang/ferropy/actions/workflows/ci.yml/badge.svg)](https://github.com/aaron-ang/ferropy/actions/workflows/ci.yml)
[![CodSpeed](https://img.shields.io/endpoint?url=https://codspeed.io/badge.json)](https://codspeed.io/aaron-ang/ferropy?utm_source=badge)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

A compiler from typed Python to native executables and Rust libraries.

Ferropy translates a Python program to [Rust](https://www.rust-lang.org) and
builds it with [Cargo](https://doc.rust-lang.org/cargo/) into a single binary.
The binary prints the same output and raises the same errors as
[CPython](https://github.com/python/cpython).

> [!IMPORTANT]
> Ferropy is experimental. Compare its output with CPython on your own
> programs before you depend on it.

## Motivation

Shipping a Python program usually means shipping an interpreter with it.
Ferropy aims to compile the program instead, so the binary runs native Rust
code rather than Python bytecode in CPython.

Ferropy is not a Python interpreter written in Rust. It translates the Python
syntax tree into Rust constructs that behave exactly as CPython does. Two tools
make that possible: [ruff](https://github.com/astral-sh/ruff) parses the
source and guarantees it is valid syntax, and
[ty](https://github.com/astral-sh/ty) proves the types that each translated
construct relies on. Ferropy builds on those guarantees instead of checking
them again at runtime, and rejects any code it cannot prove behaves as in
CPython instead of guessing.

Today Ferropy compiles only part of the language. For the rest, `--fallback`
still builds a single binary that needs no Python installed, but runs the
program in an embedded CPython. The goal is to shrink that fallback until
every program compiles to Rust.

## Getting started

Ferropy builds programs with Cargo, so install Rust with
[rustup](https://rustup.rs) first. Then install Ferropy:

```bash
cargo install --locked --git https://github.com/aaron-ang/ferropy ferropy
```

Compile a typed Python program and run it:

```python
# fib.py
def fib(n: int) -> int:
    a, b = 0, 1
    for _ in range(n):
        a, b = b, a + b
    return a


print(fib(90))
```

```bash
ferropy fib.py   # writes the executable ./fib
./fib
```

## Usage

```bash
ferropy build app.py             # build an executable (the default command)
ferropy run app.py -- ARGS       # build, then run with arguments
ferropy check app.py             # report diagnostics and write the package, without compiling
ferropy build --lib util.py      # build a Rust library crate from a module
ferropy build --fallback app.py  # embed CPython for code Ferropy rejects
```

The input can be a file or a package directory with a `__main__.py`. Ferropy
keeps the generated Cargo package in `.ferropy/` next to the input, so you can
read the Rust it emits. Run `ferropy --help` for every option.

A fallback binary bundles the installed packages the program imports, with
their metadata and licenses. A compiled module that ships its Python source,
as mypyc builds do, runs from that source, which can behave differently: a
mypyc native class can reject attribute assignments that its source accepts.
Ferropy rejects imports of other compiled modules, of modules installed only
as bytecode and of modules in zip archives. The binary does not run the
packages' `.pth` files.

The build does not search user site-packages (`pip install --user`) or
`PYTHONPATH`. It follows only `import` statements, so modules that a package
loads with `importlib.import_module`, `__import__` or entry points from
another distribution are left out. Packages run from a zip archive, so a
package that reads its data files through `os.path.dirname(__file__)`, as
pytz and babel do, cannot find them. Data read through `importlib.resources`
works.

## Getting help

To ask a question or report a bug, open an
[issue](https://github.com/aaron-ang/ferropy/issues).

## Contributing

Contributions are welcome. See the [contributing guide](CONTRIBUTING.md) to
get started.

## FAQ

<details>
<summary>Why does Ferropy reject my program?</summary>

Each rejection names a construct Ferropy cannot compile to Rust yet. Build
with `--fallback` to ship the program anyway, and open an issue with a small
example if you need that construct compiled.

</details>

<details>
<summary>What does a <code>--fallback</code> build ship?</summary>

On Linux and macOS, one executable. Windows cannot link CPython statically,
so `ferropy build` writes these files beside the executable, wherever `-o`
puts it. For a program that targets Python 3.14:

```text
app.exe
python314.dll          CPython, for the release the program targets
vcruntime140.dll       the C runtime CPython needs
vcruntime140_1.dll
python314\             extension modules such as _ssl.pyd and the DLLs they load
```

The `python3XY` names follow the target release, such as `python311.dll` for
3.11. Copy the files together. Programs built for the same release can share
them. The build replaces files with the same names, but never the input or
the executable.

</details>

<details>
<summary>Can I sign a macOS <code>--fallback</code> build?</summary>

Not yet. The build appends the program's archive after the code signature, so
`codesign` cannot re-sign the executable and Apple cannot notarize it.
On Apple silicon, `codesign --verify --strict` rejects the executable as
failing strict validation, but macOS runs it. Intel builds are unsigned.

</details>

<details>
<summary>How does a <code>--fallback</code> build differ from <code>python app.pyz</code>?</summary>

It runs the program as CPython runs a zip application, so `sys.argv` and
`__file__` match. The binary is its own interpreter, so a few values differ:

- `sys.executable`, `sys.prefix`, `sys.exec_prefix` and `sys.path[0]` are the
  binary. Running it with `-c` or `-m` starts the program again, except for
  the commands `multiprocessing` starts its workers with.
- No site-packages directory exists, and `sys.flags.no_user_site` is 1.
- `__main__.__spec__` is `None`, as under `python app.py`, so `multiprocessing`
  workers can find the functions the main module defines.
- Child processes inherit the `FERROPY_WORKER` environment variable.
- On Windows, `sys.path` also lists the `python3XY\` directory.

The standard library leaves out `tkinter`, `_tkinter`, `turtle`, `turtledemo`,
`idlelib` and `test`, and a build that imports one fails.

</details>

<details>
<summary>When do I build a library instead of an executable?</summary>

Build a library when Rust code needs to call your Python. `ferropy build --lib
util.py` writes a Cargo crate to `.ferropy/util.lib/` that exports each
top-level function as a Rust function. Add the crate as
a path dependency, and if your project is a Cargo workspace, list `.ferropy` in
its `workspace.exclude`.

</details>

<details>
<summary>How is Ferropy different from mypyc, Cython or Nuitka?</summary>

[mypyc](https://github.com/mypyc/mypyc) compiles typed Python to C extension
modules that run inside CPython. [Cython](https://cython.org) compiles Python
and its own typed superset to C extension modules.
[Nuitka](https://nuitka.net) compiles Python to C programs that link CPython.
Ferropy translates Python to Rust instead of C, and aims to run without
CPython at all.

</details>

<details>
<summary>When shouldn't I use Ferropy?</summary>

If your program depends on behavior that Ferropy rejects, or if you need a
mature tool today, use CPython or one of the tools above.

</details>

## License

Ferropy is licensed under the [Apache License 2.0](LICENSE).
