# Comparing Python compilers

Ferropy compiles supported Python into Rust and builds executables or libraries
with Cargo. Its executable fallback embeds CPython for code outside the native
subset. Other projects make different choices about output, runtime and coverage.

| Project | Compiler output | Execution model |
| --- | --- | --- |
| Ferropy | Rust source and Cargo packages | Native executables and libraries, with embedded CPython available for executable fallback. |
| [Imre](https://github.com/astral-experiments/imre) | LLVM IR compiled with Clang and linked with a Rust runtime | Ahead-of-time native compilation of a supported Python subset. |
| [Serc](https://github.com/astral-experiments/serc) | CPython-compatible bytecode and code objects | Python code continues to execute in CPython. |
| [mypyc](https://mypyc.readthedocs.io/en/latest/introduction.html) | C extension modules | Typed Python compiled for use inside CPython. |
| [Cython](https://cython.readthedocs.io/en/stable/src/quickstart/overview.html) | C or C++ compiled into extension modules | Python and Cython code integrated with CPython and native libraries. |
| [Nuitka](https://nuitka.net/user-documentation/user-manual.html) | Compiled programs and extension modules | Python applications can be distributed through standalone and onefile modes. |

Ferropy's Python extension target also uses the host CPython. Its Rust and C
library targets require native compilation. See [exports](exports.md) and
[distribution](distribution.md) for the actual interfaces and deployment limits.

## Imre and Serc

Both projects live in [astral-experiments](https://github.com/astral-experiments)
and describe themselves as experimental. The following references pin the
revisions reviewed on December 20, 2026; consult upstream for current coverage.

Imre is the closer comparison for native compilation. It shares Ruff and ty as
frontend foundations, then lowers typed operations through its own IR to LLVM.
Clang compiles and links the result with Imre's runtime. Its
[compiler design](https://github.com/astral-experiments/imre/blob/d31fa138fac4e56bf8ae15b326725932b6b9c32b/docs/design.md)
and [native-only policy](https://github.com/astral-experiments/imre/blob/d31fa138fac4e56bf8ae15b326725932b6b9c32b/docs/native-only.md)
describe a closed import graph whose operations must fit its native subset.
Unsupported interpreter behavior is rejected.

Ferropy emits Rust source that users can inspect and that rustc checks and
compiles. It also offers an embedded-interpreter path for executable coverage.
These choices place different requirements on the compiler and runtime; they
do not establish which tool is faster or more compatible on a given program.
Rust compilation checks Rust's rules, while Python behavior still needs
differential testing.

Serc addresses source-to-bytecode compilation. Its
[README](https://github.com/astral-experiments/serc/blob/b22638ac3392231a4eaf0cbbcb87fc594eea1e40/README.md)
documents `.pyc` generation, target-specific bytecode and optimization levels.
A compiler written in Rust can still produce Python bytecode: Serc's output
runs on CPython rather than becoming native function bodies. Faster bytecode
compilation and faster program execution are separate measurements.

## Choosing a tool

Use the project's supported language subset, runtime requirements and packaging
model to narrow the choice, then compare representative workloads. Check output,
exceptions and deployment behavior as well as timings. Benchmarks using different
programs, Python versions or build modes do not establish a general ranking.

Ferropy remains experimental. If it rejects behavior you need or you need a
mature tool today, use CPython or evaluate the established tools above.
