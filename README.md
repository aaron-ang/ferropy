# ferropy

[![CI](https://github.com/aaron-ang/ferropy/actions/workflows/ci.yml/badge.svg)](https://github.com/aaron-ang/ferropy/actions/workflows/ci.yml)
[![CodSpeed](https://img.shields.io/endpoint?url=https://codspeed.io/badge.json)](https://codspeed.io/aaron-ang/ferropy?utm_source=badge)
[![License](https://img.shields.io/badge/license-Apache--2.0-blue)](LICENSE)

A compiler from typed Python to native executables and Rust libraries.

ferropy type-checks a program with [ty](https://github.com/astral-sh/ty),
translates it to [Rust](https://www.rust-lang.org), and builds it with
[Cargo](https://doc.rust-lang.org/cargo/). A compiled program prints the same
output and raises the same errors as
[CPython](https://github.com/python/cpython). ferropy rejects any code it cannot
prove behaves that way, instead of guessing.

> [!IMPORTANT]
> ferropy is experimental. Compare its output with CPython on your own
> programs before you depend on it.

## Getting started

ferropy builds programs with Cargo, so install Rust with
[rustup](https://rustup.rs) first. Then install ferropy:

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
ferropy build app.py        # build an executable (the default command)
ferropy run app.py -- ARGS  # build, then run with arguments
ferropy check app.py        # report diagnostics and write the package, without compiling
ferropy build --lib util.py # build a Rust library crate from a module
```

The input can be a file or a package directory with a `__main__.py`. ferropy
keeps the generated Cargo package in `.ferropy/` next to the input, so you can
read the Rust it emits. Run `ferropy --help` for every option.

## Getting help

To ask a question or report a bug, open an
[issue](https://github.com/aaron-ang/ferropy/issues).

## Contributing

Contributions are welcome. See the [contributing guide](CONTRIBUTING.md) to
get started.

## FAQ

#### Why does ferropy reject my program?

ferropy compiles only code it can prove behaves exactly as in CPython. Each
rejection names the construct it cannot compile yet. If you need that
construct, open an issue with a small example.

#### How is ferropy different from mypyc, Cython or Nuitka?

[mypyc](https://github.com/mypyc/mypyc) compiles typed Python to C extension
modules that run inside CPython. [Cython](https://cython.org) compiles Python
and its own typed superset to C extension modules.
[Nuitka](https://nuitka.net) compiles Python to C programs that link CPython.
ferropy translates Python to Rust and refuses code whose behavior it cannot
prove.

#### When shouldn't I use ferropy?

If your program depends on behavior that ferropy rejects, or if you need a
mature tool today, use CPython or one of the tools above.

## License

ferropy is licensed under the [Apache License 2.0](LICENSE).
