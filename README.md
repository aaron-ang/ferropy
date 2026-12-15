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

## Getting help

To ask a question or report a bug, open an
[issue](https://github.com/aaron-ang/ferropy/issues).

## Contributing

Contributions are welcome. See the [contributing guide](CONTRIBUTING.md) to
get started.

## FAQ

#### Why does Ferropy reject my program?

Each rejection names a construct Ferropy cannot compile to Rust yet. Build
with `--fallback` to ship the program anyway, and open an issue with a small
example if you need that construct compiled.

#### What does a `--fallback` build ship?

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
them. `ferropy build -o` writes these files beside the executable and
replaces any with the same names, but never the input or the executable.

#### Can I sign a macOS `--fallback` build?

Not yet. The build appends the program's archive after the code signature, so
`codesign` cannot re-sign the executable and Apple cannot notarize it.
On Apple silicon, `codesign --verify --strict` rejects the executable as
failing strict validation, but macOS runs it. Intel builds are unsigned.

#### How does a `--fallback` build differ from `python app.pyz`?

It runs the program as CPython runs a zip application: `sys.argv[0]` is the
command as typed, and `__file__` lies inside the archive. The binary is its
own interpreter and has no installation, so these differ:

- `sys.path[0]` is the binary's absolute path, with symlinks resolved on Linux
  and macOS, since a command found through `PATH` has no path in
  `sys.argv[0]`.
- `sys.executable` is the binary. Running it, even with `-c` or `-m`, starts
  the program again, except for the commands `multiprocessing` starts its
  workers with.
- `sys.prefix` and `sys.exec_prefix` are the binary too, so no site-packages
  directory exists.
- User site-packages stay off: `sys.flags.no_user_site` is 1, and workers get
  `-s`.
- `__main__.__spec__` is `None`, as under `python app.py`. A zip
  application's spec stops spawn and forkserver workers from loading the main
  module, so they could not find the functions it defines.
- Every process the program starts inherits the `FERROPY_WORKER` environment
  variable, which the program's own `os.environ` leaves out.

On Windows, `sys.path` also lists the `python3XY\` directory.

The standard library leaves out `tkinter`, `_tkinter`, `turtle`,
`turtledemo`, `idlelib` and `test` on every platform, and a build that
imports one fails. Modules that CPython itself offers only on some platforms,
such as `curses` or `winreg`, stay that way.

#### When do I build a library instead of an executable?

Build a library when Rust code needs to call your Python. `ferropy build --lib
util.py` writes a Cargo crate to `.ferropy/util.lib/` that exports each
top-level function as a Rust function. Add the crate as
a path dependency, and if your project is a Cargo workspace, list `.ferropy` in
its `workspace.exclude`.

#### How is Ferropy different from mypyc, Cython or Nuitka?

[mypyc](https://github.com/mypyc/mypyc) compiles typed Python to C extension
modules that run inside CPython. [Cython](https://cython.org) compiles Python
and its own typed superset to C extension modules.
[Nuitka](https://nuitka.net) compiles Python to C programs that link CPython.
Ferropy translates Python to Rust instead of C, and aims to run without
CPython at all.

#### When shouldn't I use Ferropy?

If your program depends on behavior that Ferropy rejects, or if you need a
mature tool today, use CPython or one of the tools above.

## License

Ferropy is licensed under the [Apache License 2.0](LICENSE).
