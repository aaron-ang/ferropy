# Contributing to Ferropy

Thank you for your interest in Ferropy. This guide explains how to set up the
repository, run the checks, and send a change.

## Finding ways to help

Issues labeled
[`good first issue`](https://github.com/aaron-ang/ferropy/labels/good%20first%20issue)
or [`help wanted`](https://github.com/aaron-ang/ferropy/labels/help%20wanted)
are ready for outside contributions. Comment on an issue before you start, so
two people do not work on the same thing.

Discuss a new feature in an issue before you open a pull request for it.
Supporting a Python construct means matching what the Python documentation
guarantees and the exceptions CPython raises, and the design needs agreement
first.

## Reporting issues

[Open an issue](https://github.com/aaron-ang/ferropy/issues) with:

- the smallest Python program that shows the problem
- the command you ran and its full output
- the Python version you compared against, and your operating system

If Ferropy compiled a program that behaves differently from CPython, include
CPython's output too. A silent mismatch is the most serious kind of bug.

## Setup

You need:

- a stable Rust toolchain from [rustup](https://rustup.rs), at least the
  `rust-version` in [`Cargo.toml`](Cargo.toml)
- [cargo-nextest](https://nexte.st) to run the tests
- [cargo-insta](https://insta.rs) to review snapshots
- [cargo-machete](https://github.com/bnjbvr/cargo-machete) to check for
  unused dependencies
- current patch versions of every Python release in
  [`crates/ferropy/.python-versions`](crates/ferropy/.python-versions), including
  the free-threaded builds. CI installs them through [uv](https://docs.astral.sh/uv/).
  Tests use its `pythonX.Y` executables on `PATH`, with `py -X.Y` as a Windows
  fallback. For a single release, set `FERROPY_TEST_PYTHON` to the release and
  `PYO3_PYTHON` to the path printed by
  `uv python find --managed-python "$FERROPY_TEST_PYTHON"`.

```bash
cargo install --locked cargo-nextest cargo-insta cargo-machete
```

### Faster local builds

Development and test builds keep file names and line numbers in backtraces.
To inspect local variables in a debugger, use
`CARGO_PROFILE_DEV_DEBUG=full cargo build -p ferropy`.

## Repository layout

- `crates/ferropy` is the compiler: the command-line tool, the strict gate,
  and the Rust emitter.
- `crates/ferropy-runtime` is the runtime that compiled programs link. It must
  never depend on ty, ruff, salsa or PyO3.
- `crates/xtask` holds repository tasks. Run them with `cargo xtask`.
- `docs` holds user guides, compiler architecture and comparisons with other tools.
- `examples` holds runnable workflows. The default Python CI jobs smoke-test those
  files directly; detailed regressions stay in the existing fixtures.

See [how the compiler works](docs/architecture.md) for the analysis and runtime
paths, and the [README](README.md#documentation) for user documentation.

Cargo workspace metadata and shared dependency requirements live in the root
[`Cargo.toml`](Cargo.toml). Run `cargo xtask codegen` after changing the embedded
runtime, CPython or host crate's manifest; CI checks the generated standalone
manifests with `cargo xtask codegen --check`.

[`crates/ferropy/.python-versions`](crates/ferropy/.python-versions) declares
supported releases. [`crates/ferropy/.python-version`](crates/ferropy/.python-version)
selects the default used by CI, tools and generated-Rust snapshots. Build scripts
and CI read these files directly.

## Running checks

Each workflow runs the same jobs whenever it starts:

| Workflow | Starts on | Runs |
| --- | --- | --- |
| [`ci.yml`](.github/workflows/ci.yml) | pull requests, main | lint, tests, and every supported Python release on Linux and Windows, with the default release on macOS |
| [`macos.yml`](.github/workflows/macos.yml) | main, on request | the other releases on macOS, and the default release on Intel |
| [`corpus.yml`](.github/workflows/corpus.yml) | main | the corpus acceptance report |
| [`codspeed.yml`](.github/workflows/codspeed.yml) | pull requests, main, on request | benchmarks |
| [`kani.yml`](.github/workflows/kani.yml) | pull requests and main, when the runtime changes | [proofs of integer operations](#proving-integer-operations); not required to merge |

Workflows say when and where jobs run. The steps they share are in
[`.github/actions`](.github/actions). Before merging a change to the CPython host,
the build, linking, the C ABI or CI, run the macOS jobs on its branch with
`gh workflow run macos.yml --ref <branch>`, and again after later commits.

These commands cover most of CI:

```bash
cargo fmt --all --check
CARGO_BUILD_WARNINGS=deny cargo clippy --all-targets --all-features --locked
CARGO_BUILD_WARNINGS=deny cargo doc --no-deps --all-features --locked
cargo machete
cargo xtask codegen --check
cargo nextest run --all-features --locked
cargo test --doc --all-features --locked
```

To select one release, set `FERROPY_TEST_PYTHON` to the expected release and
`PYO3_PYTHON` to its interpreter path. Both the differential tests and PyO3 use
that interpreter; the tests reject a mismatched release or threading mode.
For example:

```sh
export FERROPY_TEST_PYTHON="$(cat crates/ferropy/.python-version)"
export PYO3_PYTHON="$(command -v "python$FERROPY_TEST_PYTHON")"
cargo nextest run --locked --all-features
```

Set `FERROPY_OPTIMIZED=1` to compile test programs with optimizations, as one
CI job does. The C ABI integration test also needs the platform C compiler,
located through the `cc` crate, to compile a client against the generated header
and shared library.

To run only the example workflows:

```sh
cargo nextest run --locked --all-features --test fallback examples::
```

The Rust workflow also checks its caller with `cargo fmt`, using the edition
declared in the example's manifest after its library dependency is generated.

## Writing tests

[`tests/conventions.rs`](crates/ferropy/tests/conventions.rs) checks some of
these rules and explains how to fix each violation. Extend it when a new shortcut
lets tests drift.

### Placement

- Test library internals in unit tests beside the code, in
  `src/<module>/tests.rs`. Test the command line from `crates/ferropy/tests`,
  with one binary per area. Add a module to an existing binary before adding a
  binary.
- Share integration test helpers through `tests/support` once a second binary
  needs them, or when they run the command line or another process. Check the
  index in `support/mod.rs` before writing one. A helper for one area stays in
  that area's binary.

### Comparing with CPython

Most codegen tests run a program natively and under each supported Python
release and compare the output. Choose the helper by what the program does:

- `differential::compare(program)` for behavior.
- `compare_unordered` when the program prints sets.
- `compare_error` for errors. It compares stdout, the exit status and the
  exception type.

For a new operation on built-in values, add cases to the programs in
`tests/fixtures/exhaustive`, which compare the operation with CPython on every
small input and on edge values. Write each one as a function that takes its
operands. `mixed.py` imports every program and runs these functions on the
interpreter's objects, as a build without `--strict` does, so import a new
program there too. Its test fails when a function runs from source instead. It
leaves out the programs for `math`, because such a build calls the
interpreter's `math`.

Depend on no other external program except the Rust toolchain and, for the
[proofs](#proving-integer-operations), Kani. The C ABI
integration test may also use the existing platform C compiler, and macOS tests
may use `codesign`.

### Proving integer operations

[`proofs.rs`](crates/ferropy-runtime/proofs.rs) checks small integer operations
against Python's documented rules with the [Kani](https://model-checking.github.io/kani/)
model checker, which covers every input instead of samples. Install the version
of `kani-verifier` that [`kani.yml`](.github/workflows/kani.yml) pins with
`cargo install --locked kani-verifier@<version>`, then run:

```bash
cargo kani setup
cargo kani -p ferropy-runtime --no-default-features -Z stubbing
```

The proofs hold for these inputs:

- Every `i64` operand of `+`, `-`, `*`, `~` and negation, every `i64` shifted
  left by 0 to 63, and 2 and -2 to the power 0 to 63: the result is right, and
  the operation switches to big integers exactly when it must.
- Every pair of `i64` operands of `&`, `|`, `^`, `==` and the order comparisons,
  and every `i64` shifted right by any `i64` that is not negative: the result.
- Every `i64` compared with every big integer that fits in 64 bits and a sign.
- Every pair of `i64` operands of `%` and `divmod`: the remainder's sign and
  size. The whole rule, with the quotient, is proved for 8-bit operands.
- Every pair of `i64` operands of `/`: the native division takes them only if
  `f64` holds both exactly. The quotient is proved for 8-bit operands.
- Every `i64`: its conversion to `float`, an index and a C `int`, its hash, and
  the repeat count that it gives.
- Every `i64` index and every sequence length: the position it selects.
- Every `i64` or omitted bound of a search, such as `find` or `index`, and every
  length: the positions searched.
- Every `i64` or omitted slice bound and step, and every length: the first
  position, and whether the slice is empty. The number of positions and the
  first two are proved for lengths up to 255 and steps that fit in `i8`.
- Every `i64` bound and step of `range`: its truth and the first three integers.
  For the integers, the step `i64::MIN`, and a negative step with the stop
  `i64::MAX`, are left out.

Except in the comparison with big integers, the proofs replace the big integer
code with stubs. They show neither that the right big integer operation runs nor
what it returns, which includes other left shifts and powers and the errors for
a negative count or a zero divisor. Kani runs out of time on the full remainder
rule for 16-bit operands and on the length of a `range`, and out of memory on
the addition of two `BigInt` values. It crashes on `in` for a `range`.
The proofs therefore add to the comparisons with CPython and never replace them.

When you add a proof, state the rule from the Python documentation instead of
copying the implementation, and break the function once to see the proof fail.

### Snapshots

- Snapshot generated Rust with `assert_translation!(program)` only where its
  shape matters and the output cannot show it, such as a clone, a borrow or a
  skipped check. Give a new snapshot only the few lines that need it.
- Pin strict-gate rejection reports with inline snapshots. One test may hold
  several related ones, since `cargo insta test` reports every mismatch.
- Check other output for a fragment with `contains` when it holds temporary
  paths, tracebacks or the release, and say why in a comment.

When a change alters a snapshot on purpose, read it and accept it with
`cargo insta review`. Never accept a snapshot you have not read.

### Python sources

- Write multi-line sources with `indoc!` or `formatdoc!`, and keep `"\n"` for
  one-line sources.
- Move a long single-module program to `tests/fixtures/<name>.py` and load it
  with `include_str!`. Move a program with several modules, or one that other
  tools read, to `tests/fixtures/<name>/` and load it with `Program::fixture`.

## Making a change

Before you write code, read the design principles and Rust conventions in
[`AGENTS.md`](AGENTS.md). They apply to every contributor.

The [mutable-value ownership contract](docs/ownership.md) governs container
storage, aliasing, lifetime and borrow optimizations in generated Rust.

When you send a pull request:

1. Split the work into commits that each make one logical change. Reviewers
   read the branch diff, and the pull request is squashed on merge.
2. Write commit messages in the
   [Conventional Commits](https://www.conventionalcommits.org) style, such as
   `feat: support set literals` or `fix(runtime): ...`.
3. Run the checks above before you push.
4. In the pull request description, explain the change and link the issue it
   addresses.

## License

Unless you explicitly state otherwise, contributions intentionally submitted
for inclusion in Ferropy are licensed under [MIT](LICENSE-MIT) or
[Apache License 2.0](LICENSE-APACHE), at the recipient's option, without additional
terms or conditions. Third-party materials retain their existing licenses.
