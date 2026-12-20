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

Today Ferropy compiles only part of the language. For the rest, Ferropy
embeds CPython by default. The target machine needs no Python installation.
On Python 3.12 and later, except on free-threaded builds, supported functions
that ty fully types still run as native code on CPython's objects.
[Why Ferropy embeds CPython](docs/fallback.md) explains what the fallback
covers and why.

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
ferropy build --python util.py   # build an importable CPython extension

ferropy build --c-abi finance.py # build a native shared library and C header
ferropy build --strict app.py    # fail if the program needs CPython
ferropy clean                    # remove unused unpacked programs and standard libraries
```

`ferropy run` executes a private temporary copy of the binary and its companion
libraries, then removes the copy when the program exits. Later builds cannot
replace it, and no build lock is held while it runs. The Rust build interface
returns an artifact handle that keeps temporary files alive until dropped;
explicit outputs written with `-o` remain on disk.

Run `ferropy --help` for every option.

## Getting help

To ask a question or report a bug, open an
[issue](https://github.com/aaron-ang/ferropy/issues).

## Contributing

Contributions are welcome. See the [contributing guide](CONTRIBUTING.md) to
get started.

## FAQ

<details>
<summary>Where does Ferropy write the generated Rust?</summary>

The input can be a file or a package directory with a `__main__.py`. Ferropy
keeps the generated Cargo package in `.ferropy/` next to the input, so you can
read the Rust it emits.

</details>

<details>
<summary>Why does Ferropy reject my program?</summary>

Run `ferropy check app.py` to see which constructs Ferropy cannot compile
to Rust yet. By default, `ferropy build` and `ferropy run` embed CPython
when the program fails this check. The first such build downloads CPython
for the target release. Pass `--strict` to either command to fail instead.
Library builds always use strict mode.

Open an issue with a small example if you need a construct compiled.

</details>

<details>
<summary>What does a fallback build ship?</summary>

On Linux and macOS, one executable. Windows cannot link CPython statically,
so `ferropy build` writes these files beside the executable, wherever `-o`
puts it. For a program that targets Python 3.14:

```text
app.exe
python314.dll          CPython, for the release the program targets
python3.dll            the stable ABI, if a bundled extension module needs it
vcruntime140.dll       the C runtime CPython needs
vcruntime140_1.dll
```

The DLL's name follows the target release, such as `python311.dll` for
3.11 and `python314t.dll` for 3.14t. Copy the files together. Programs built
for the same release can share them. The build replaces files with the same
names, but never the input or the executable.

</details>

<details>
<summary>Which packages does a fallback build bundle?</summary>

A fallback binary bundles the installed packages the program imports, with
their metadata, licenses, package data and shared libraries. Compiled
extension modules run as in CPython, and win over Python source of the same
name, as mypyc builds ship. Since compiled code can import modules that no
source names, a package with extension modules comes with every module it
has and the packages those import.

Ferropy rejects an extension module that an import reaches and that cannot
load in the binary: one for another Python release or platform, one that
defines no function to initialize it, one that calls C API the release
lacks, or one that loads a shared library its package does not ship and not
every system has. It does not check an extension module that only imports
inside functions of installed packages reach, nor one that comes only with
its package, as each fails only if it runs. Ferropy also rejects modules
installed only as bytecode and modules in zip archives. The binary does not
run the packages' `.pth` files.

The build does not search user site-packages (`pip install --user`) or
`PYTHONPATH`. It follows only `import` statements, so modules that a package
loads with `importlib.import_module`, `__import__` or entry points from
another distribution are left out. Name such modules with `--include`, as in
`ferropy build --include plugins.csv app.py`.

</details>

<details>
<summary>Where does a fallback build with extension modules run?</summary>

Where its wheels run. On Linux, a wheel's manylinux tag names the oldest
glibc it needs, such as 2.28 for `manylinux_2_28`. On macOS, the version in
a wheel's tag, such as 14.0 for `macosx_14_0_arm64`, is the oldest macOS it
runs on. The binary needs the newest of these and CPython's own. On
Windows, a wheel that needs the Visual C++ runtime without shipping it
needs it installed, as under CPython.

The binary loads extension modules from its cache, so the cache must be on
a file system that allows running code. If the user cache directory is
mounted `noexec`, point the binary to another with `FERROPY_CACHE_DIR`.

</details>

<details>
<summary>Can a fallback build run without the GIL?</summary>

A fallback binary runs on the free-threaded build of CPython, without the
GIL, when `--python-version` names one, as in `--python-version 3.14t`, or
when the program's Python environment is the free-threaded build of the
release it targets. Windows environments
do not show their build, so there the `t` suffix selects it. Free-threaded
builds start at 3.14t.

Free-threaded targets currently use source fallback. The internal CPython support
crate requires 3.14.11 or 3.15.3 and later to honor native-loop GC stop requests;
earlier patch releases keep running from source.

</details>

<details>
<summary>Where does Ferropy cache files?</summary>

Ferropy caches files in `ferropy/` under the user cache directory (`~/.cache`
on Linux and macOS, `%LOCALAPPDATA%` on Windows), or in `FERROPY_CACHE_DIR`.
A binary resolves a relative `FERROPY_CACHE_DIR` at startup. Its
`multiprocessing` workers reuse that directory even after `os.chdir()`.
Builds download each CPython once into `python/`; put an archive at
`python/<name>.tar.zst` to build offline. A binary's first run unpacks its program and
packages into `run/<hash>/`. Binaries with the same standard library share
one copy under `stdlib/<hash>/`. Each binary can restore either directory
from its embedded archives.

Run `ferropy clean` to remove unused unpacked programs and standard libraries.
It skips entries in use and keeps downloaded interpreters, Cargo build
artifacts and the lock files that coordinate cache access. Directories from
older binaries that cannot signal active use are left alone.

</details>

<details>
<summary>How do I sign a fallback build?</summary>

Like any executable: the program lives in a section that the signature
covers. macOS builds are signed ad hoc. To distribute, sign with a Developer ID
and notarize. The hardened runtime loads only libraries that the same team
signed, so a program with extension modules, which wheels ship signed by
others or ad hoc, needs the `com.apple.security.cs.disable-library-validation`
entitlement:

```bash
cat > entitlements.plist <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>com.apple.security.cs.disable-library-validation</key>
  <true/>
</dict>
</plist>
EOF
codesign --force --options runtime --timestamp --entitlements entitlements.plist \
  --sign "Developer ID Application: Your Name (TEAMID)" app
ditto -c -k --keepParent app app.zip
xcrun notarytool submit app.zip --keychain-profile "notary" --wait
```

On Windows, sign the executable and its DLLs:

```powershell
signtool sign /fd SHA256 /tr http://timestamp.digicert.com /td SHA256 /a app.exe python314.dll
```

</details>

<details>
<summary>How does a fallback build differ from <code>python app.py</code>?</summary>

It runs like `python app.py` from the unpacked directory, except:

- `__file__` names its copy of the entry file, `program/__main__.py`,
  `sys.path[0]` the `program/` directory, and `sys.prefix` the shared
  standard library directory.
- `sys.argv[0]` and `sys.executable` are the binary. Running it with `-c` or
  `-m` starts the program again, except for `multiprocessing` workers.
- The binary uses its own home, standard library and bundled packages.
  It ignores `PYTHONHOME`, `PYTHONPLATLIBDIR`, `PYTHONPATH` and user
  site-packages. With `PYTHONSAFEPATH=1`, the bundled `program/` directory
  still comes first. The working directory stays off the search path.
- Child processes inherit `FERROPY_WORKER`.

Other interpreter settings, including `PYTHONOPTIMIZE`, `PYTHONWARNINGS`,
`PYTHONDONTWRITEBYTECODE`, `PYTHONUTF8` and `PYTHONINSPECT`, follow CPython.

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

Install the Python identity decorator from the repository:

```sh
python -m pip install "git+https://github.com/aaron-ang/ferropy.git#subdirectory=crates/ferropy/python"
```

From a Ferropy checkout, use `python -m pip install ./crates/ferropy/python`.
The decorator returns the original callable without compiling it. For
`greetings.py`:

```python
import ferropy


def prefix() -> str:
    return "Hello, "


@ferropy.export
def greet(name: str) -> str:
    return prefix() + name
```

Build with `ferropy build --lib greetings.py` and add the generated crate:

```toml
[dependencies]
greetings = { path = ".ferropy/greetings.lib" }
```

Rust callers can use `greetings::greet("Ada".into())?`; `prefix` stays internal.

When any top-level function is marked, only marked functions get public Rust
wrappers. A marker can export a leading-underscore name. Without markers, the
existing convention exports every top-level function whose name does not start
with an underscore. Import aliases are supported. Other decorators remain
subject to the strict gate.

</details>

<details>
<summary>Can an existing Python application import compiled functions?</summary>

`ferropy build --python greetings.py` produces `greetings` with the target
interpreter's extension suffix. Import it normally with `from greetings import
greet`; the source file and the Python `ferropy` package are unnecessary at run
time. Export selection follows the same `@ferropy.export` rules as Rust libraries.
Use `-o` to choose an output file or directory, and `--debug` for a faster build.

The target interpreter must be installed. Ferropy discovers the Python
environment or a versioned interpreter on `PATH`. Set `PYO3_PYTHON` to choose an
executable explicitly, with `--python-version` selecting its release. Rebuild the
extension for another patch release or prerelease: its constants and exception
positions come from that interpreter's compiler. The extension uses the host
CPython and embeds no interpreter.
External `PYO3_CONFIG_FILE` overrides are rejected so the build configuration
cannot disagree with the selected interpreter.

This target strictly checks the module and compiles its top-level function
bodies, including private helpers. Module initialization runs as Python in a
private implementation namespace. Only selected functions become public;
their `__globals__` refers to that private namespace. Reassigning a public module
attribute changes the public binding without rebinding another function's
private global. Classes, first-party module imports and free-threaded CPython
are currently rejected. Other unsupported functions and signatures produce
strict-gate diagnostics. Wheel distribution is not included.


</details>

<details>
<summary>Can C or C++ call the generated code without Python?</summary>

`ferropy build --c-abi finance.py` builds a native shared library and `finance.h`
in the current directory. Use `-o existing-directory` to choose their destination.
The library keeps its original platform filename so native linkers can locate it.
The C ABI uses the same export selection as `--lib`, requires native compilation,
and never includes CPython or an interpreter fallback.

The initial interface accepts builtin `float` and `bool` annotations on all
parameters and returns. They map to C `double` and `bool`; defaults still require
an argument from C. Names must use portable ASCII identifiers. Integer, string,
container, optional and ownership interfaces are not supported yet.

For `calculate_tax(amount: float) -> float` in `finance.py`, the header declares
`ferropy_finance_calculate_tax(double amount, double *result,
Ferropy_finance_Error *error)`. Status zero writes `result`. Other statuses leave
it untouched: 1 reports a Python exception, 2 a caught Rust panic, 3 an invalid
null output or error buffer, and 4 a return kind incompatible with the declared
ABI. Python permits a float-annotated function to return an integer or boolean;
Ferropy reports status 4 instead of coercing or narrowing that value. Function
side effects may already have happened when a call fails.

The optional error structure accepts a caller-owned UTF-8 buffer and its byte
capacity. Its `required` output gives the full message size including the final
NUL; shorter buffers receive a complete UTF-8 prefix and a NUL when capacity is
nonzero. The header documents pointer validity and disjointness requirements.
No runtime-owned value or allocation crosses the interface.

The first calling thread owns the module's state. Calls from another thread
return status 1, even after the owner exits. Keep the library loaded while
threads that called it remain alive. A future ownership interface can broaden
this restriction without exposing the current runtime representation.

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
