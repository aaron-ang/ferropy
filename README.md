# Ferropy

[![CI](https://github.com/aaron-ang/ferropy/actions/workflows/ci.yml/badge.svg)](https://github.com/aaron-ang/ferropy/actions/workflows/ci.yml)
[![CodSpeed](https://img.shields.io/endpoint?url=https://codspeed.io/badge.json)](https://codspeed.io/aaron-ang/ferropy?utm_source=badge)
[![License](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue)](LICENSE-MIT)

Compile typed Python into native executables and libraries.

Ferropy translates supported Python to Rust and builds it with Cargo. By
default, code that cannot compile natively runs in an embedded CPython, so
executables can run without a separate Python installation. Supports Python
3.11–3.15 on Linux, macOS, and Windows.

> [!IMPORTANT]
> Ferropy is experimental. Compare its output with CPython on your own
> programs before you depend on it.

## Getting started

Install a [Rust toolchain](https://rustup.rs) and platform C build tools, then
install Ferropy from Git. See [installation](docs/installation.md) for details.

```sh
cargo install --locked --git https://github.com/aaron-ang/ferropy ferropy
```

Save this as `square.py`:

```python
def square(x: int) -> int:
    return x * x


print(square(12))
```

```sh
ferropy run square.py
```

This prints `144`. Use `ferropy build square.py` to keep the executable, or
`ferropy check square.py` to check native support and inspect the generated Rust.

## Documentation

- [Installation](docs/installation.md)
- [Commands, Python targets and caches](docs/usage.md)
- [Runnable example workflows](examples/README.md)
- [Rust, Python and C/C++ libraries](docs/exports.md)
- [Distributing and signing programs](docs/distribution.md)
- [How the compiler works](docs/architecture.md)
- [Why Ferropy embeds CPython](docs/fallback.md)
- [Known differences from CPython](docs/differences.md)
- [Comparison with Imre, Serc and other Python compilers](docs/comparison.md)

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Report bugs and ask questions in
[GitHub issues](https://github.com/aaron-ang/ferropy/issues).

Licensed under [MIT](LICENSE-MIT) or [Apache License 2.0](LICENSE-APACHE), at
your option. Third-party materials retain their [own terms](NOTICE).
