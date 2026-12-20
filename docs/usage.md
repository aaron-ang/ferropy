# Using Ferropy

The input can be a Python file or a package directory containing `__main__.py`.
`ferropy app.py` is shorthand for `ferropy build app.py`. For a file whose name
is a subcommand, use the explicit form, such as `ferropy build build`.

## Commands

| Command | Purpose |
| --- | --- |
| `ferropy build app.py` | Build an executable; this is the default command. |
| `ferropy run app.py -- ARGS` | Build and run with arguments. |
| `ferropy check app.py` | Report diagnostics and write the Cargo package without compiling. |
| `ferropy build --lib util.py` | Build a Rust library crate. |
| `ferropy build --python util.py` | Build an importable CPython extension. |
| `ferropy build --c-abi finance.py` | Build a native shared library and C header. |
| `ferropy build --strict app.py` | Fail if the program needs CPython. |
| `ferropy clean` | Remove unused files from the cache. |

`ferropy run` executes a private temporary copy of the binary and its companion
libraries, then removes the copy when the program exits. Later builds cannot
replace it, and no build lock is held while it runs. If `ferropy` is killed
first, the first run or `ferropy clean` after the program exits removes the
copy. The Rust build interface returns an artifact handle that keeps
temporary files alive until dropped; explicit outputs written with `-o` remain
on disk.

Run `ferropy --help` for every option. See [exports](exports.md) for library
targets and [distribution](distribution.md) for deploying an executable.

## Generated Rust

Ferropy keeps the generated Cargo package in `.ferropy/` next to the input,
so you can read the Rust it emits.

`check` reports the strict gate's diagnostics and writes the generated Cargo
package when accepted. It does not compile it. A rejected check writes no
partial Rust output. Use `ferropy check --dump-types app.py` to inspect expression
types instead.

## Native support and fallback

Run `ferropy check app.py` to see which constructs Ferropy cannot compile
to Rust yet. By default, `ferropy build` and `ferropy run` embed CPython
when the program fails this check. The first such build downloads CPython
for the target release. Pass `--strict` to either command to fail instead.
Library builds always use strict mode.

Open an issue with a small example if you need a construct compiled.

[Why Ferropy embeds CPython](fallback.md) explains the execution model.
[Known differences](differences.md) describes the current compatibility limits.

## Python target

Use `--python-version` to select a target explicitly:

```sh
ferropy build --python-version 3.13 app.py
```

A fallback binary runs on the free-threaded build of CPython, without the
GIL, when `--python-version` names one, as in `--python-version 3.14t`, or
when the program's Python environment is the free-threaded build of the
release it targets. Windows environments do not show their build, so there the
`t` suffix selects it. Free-threaded builds start at 3.14t.

Free-threaded targets currently run every function from source. See
[How a fallback build differs from CPython](differences.md).

## Build profile

For native executable and library compilation, `--debug` selects Cargo's dev
profile. Mixed programs currently build their generated native crate in
release even with this flag. The shared source-only interpreter host is also
built in release.

## Cache and cleanup

Ferropy stores downloaded interpreters and extracted programs in `ferropy/`
under the user cache directory (`~/.cache` on Linux and macOS,
`%LOCALAPPDATA%` on Windows), or in `FERROPY_CACHE_DIR`.
A binary resolves a relative `FERROPY_CACHE_DIR` at startup. Its
`multiprocessing` workers reuse that directory even after `os.chdir()`.
Builds download each CPython once into `python/`; put an archive at
`python/<name>.tar.zst` to build offline. A binary's first run unpacks its program and
packages into `run/<hash>/`. Binaries with the same standard library share
one copy under `stdlib/<hash>/`. Each binary can restore either directory
from its embedded archives. `ferropy run` copies the binary it runs into
`tmp/`.

Cargo build artifacts use `CARGO_TARGET_DIR`, or `ferropy/target/` under the
default user cache directory. `FERROPY_CACHE_DIR` does not relocate them.

Run `ferropy clean` to remove unused unpacked programs and standard libraries,
and the copies in `tmp/` that killed runs left behind. It skips entries in use
and keeps downloaded interpreters, Cargo build artifacts and the lock files
that coordinate access to `run/` and `stdlib/`. Directories from
older binaries that cannot signal active use are left alone.
