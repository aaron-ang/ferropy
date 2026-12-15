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
ferropy build --fallback app.py  # embed CPython for code Ferropy rejects (Linux, macOS)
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

#### Can I sign a macOS `--fallback` build?

Not yet. The build appends the program's archive after the code signature, so
`codesign` cannot re-sign the executable and Apple cannot notarize it.
On Apple silicon, `codesign --verify --strict` rejects the executable as
failing strict validation, but macOS runs it. Intel builds are unsigned.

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
