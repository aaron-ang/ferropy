# Installation

Ferropy currently installs from source. Packaged releases are tracked in
[#30](https://github.com/aaron-ang/ferropy/issues/30).

## Build tools

Install a stable Rust toolchain with [rustup](https://rustup.rs). Its version
must meet `rust-version` in [Cargo.toml](../Cargo.toml). Building Ferropy and
native programs also needs platform C build tools and a linker. On Windows,
use the MSVC toolchain and Visual Studio's C++ build tools; on macOS, install
the Xcode Command Line Tools.

Installing a prebuilt compiler in a future release will avoid compiling
Ferropy itself. Compiling Python into native Rust code will still require
its build tools.

The first program build may download Rust dependencies and, when fallback is
needed, CPython. An offline first build is not currently guaranteed.

## Install the compiler

```sh
cargo install --locked --git https://github.com/aaron-ang/ferropy ferropy
ferropy --version
```

Source installation builds dependencies including ty and Ruff, so allow time
for the first build. From a checkout, install with:

```sh
cargo install --locked --path crates/ferropy
```

See [usage](usage.md) for commands and [contributing](../CONTRIBUTING.md) for
setting up the test suite.

## Python export markers

To run Python source containing `@ferropy.export` directly in CPython, install
the marker package in that program's Python environment:

```sh
python -m pip install "git+https://github.com/aaron-ang/ferropy.git#subdirectory=crates/ferropy/python"
```

From a checkout:

```sh
python -m pip install ./crates/ferropy/python
```

Use the same checkout or revision as the compiler. This package currently
provides the identity decorator and typing information; it does not install
the compiler. The decorator returns the original callable without compiling
it. See [library exports](exports.md).

An isolated tool environment does not make its Python modules available to
another project environment. Install the markers where the decorated source
runs. A generated executable or Python extension does not need this marker
package installed at run time.
