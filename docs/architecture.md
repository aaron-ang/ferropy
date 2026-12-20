# How Ferropy works

Ferropy translates supported Python into Rust and builds the generated Cargo
package. Its goal is to preserve CPython's observable behavior while moving
supported operations into native code.

Compilation pipeline and `ferropy build` targets:

```mermaid
flowchart LR
    source["Python source"] --> analysis["Ruff and ty"]
    analysis --> rust["Ferropy<br/>Generated Rust"]
    rust --> build["Cargo and rustc"]
    build -->|"default"| executable["Executable<br/>Run directly"]
    build -->|"--lib"| library["Rust crate<br/>Call from Rust"]
    build -->|"--python"| python["Python extension<br/>Import from CPython"]
    build -->|"--c-abi"| c["C ABI shared library<br/>and C header"]
```

## Analysis and generated Rust

[Ruff](https://github.com/astral-sh/ruff) parses the source, and
[ty](https://github.com/astral-sh/ty) supplies type information and diagnostics.
Ferropy uses those facts to choose representations, check its supported subset,
and preserve Python's evaluation order. A type annotation alone does not prove
that a value is unique or establish Rust borrowing rules.

The generated source stays in `.ferropy/` beside the input. Cargo and rustc
check and compile that Rust, including its types and borrows. Those checks do
not prove Python equivalence; differential tests compare supported behavior
with each supported CPython release.

## Runtime paths

- A program that passes the strict gate uses the native Rust runtime for
  Python-specific behavior such as arbitrary-precision integers, numeric
  kinds, shared containers and exceptions. The runtime is independent of the
  compiler and PyO3. Its sources are embedded in Ferropy and copied into a
  versioned build directory, so generated code uses the matching runtime.
- By default, a program outside the native subset runs with an embedded
  CPython. Supported, typed functions can have native Rust bodies operating on
  CPython's objects. This is a separate CPython support crate, with the release
  and threading limits described in [known differences](differences.md).
- Rust and C library targets require the native subset. Python extensions use
  the target interpreter and the CPython object backend. See [exports](exports.md).

[Why Ferropy embeds CPython](fallback.md) explains the coverage and dependency
tradeoffs. The embedded interpreter supports untyped code and existing C-backed
packages while native coverage grows.

## Build and execution

A build writes a Cargo package and holds its program lock until the output has
been copied to its destination. `run` receives an owned temporary artifact and
retains it while waiting for the program. Another build can proceed without
replacing that executable. The Rust build API returns an artifact handle;
dropping it removes temporary outputs, while explicit outputs remain on disk.

Deployment layout, library compatibility and signing are covered in
[distribution](distribution.md); downloads and unpacked caches are covered in
[usage](usage.md#cache-and-cleanup).
