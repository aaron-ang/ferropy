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

On x86-64 GNU/Linux, Rust already tries LLD by default. On ARM64 GNU/Linux
with rustup and GCC, use the following command to speed up the final link.
It selects Rust's bundled LLD for the Ferropy CLI only.

```bash
cargo rustc --locked -p ferropy --bin ferropy -- \
  -C "link-arg=-B$(rustc --print target-libdir)/../bin/gcc-ld" \
  -C link-arg=-fuse-ld=lld
```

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

Workflows say when and where jobs run. The steps they share are in
[`.github/actions`](.github/actions). Before merging a change to the CPython host,
the build, linking, the C ABI or CI, run the macOS jobs on its branch with
`gh workflow run macos.yml --ref <branch>`, and again after later commits.

These commands cover most of CI:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --all-features --locked -- -D clippy::pedantic -D warnings
cargo nextest run --workspace --all-features --locked
cargo test --workspace --doc --all-features --locked
```

To select one release, set `FERROPY_TEST_PYTHON` to the expected release and
`PYO3_PYTHON` to its interpreter path. Both the differential tests and PyO3 use
that interpreter; the tests reject a mismatched release or threading mode.
For example:

```sh
export FERROPY_TEST_PYTHON="$(cat crates/ferropy/.python-version)"
export PYO3_PYTHON="$(command -v "python$FERROPY_TEST_PYTHON")"
cargo nextest run --workspace --locked --all-features
```

Set `FERROPY_OPTIMIZED=1` to compile test programs with optimizations, as one
CI job does. The C ABI integration test also needs the platform C compiler,
located through the `cc` crate, to compile a client against the generated header
and shared library.

To run only the example workflows:

```sh
cargo nextest run --workspace --locked --all-features --test codegen -E 'test(examples::)'
```

The Rust workflow also checks its caller with `cargo fmt`, using the edition
declared in the example's manifest after its library dependency is generated.

### Snapshots

Most codegen tests run a program natively and under each supported Python
release and compare the output, without a snapshot. A few also snapshot the Rust
that Ferropy emits, where its shape matters and the output cannot show it, such
as a value moved instead of cloned. When a change alters a snapshot on purpose,
review it and accept it:

```bash
cargo insta review
```

Never accept a snapshot you have not read.

## Making a change

Before you write code, read the design principles and Rust conventions in
[`AGENTS.md`](AGENTS.md). In short:

- Ferropy relies on ty for correctness and rejects any construct it cannot
  prove safe, instead of emulating CPython at runtime.
- Ferropy uses an established, maintained crate or its own
  crates instead of hand-written code that does the same job.
- Ferropy targets production code that leans on third-party packages and the
  standard library, so it prefers reusable primitives, such as dunders and
  protocols, over per-function special cases.
- More code moves onto the native Rust runtime over time; the CPython
  fallback is a bridge. Prefer designs whose CPython-side parts the Rust
  runtime can later replace.
- Every supported construct matches what the Python documentation guarantees
  and raises the exception type CPython raises, at the same point, on each
  supported Python release. A differential test compares them. Error messages
  use one wording for every release.
- Every rejection names the construct and uses the shared message helper.

The [mutable-value ownership contract](docs/ownership.md) governs container
storage, aliasing, lifetime and borrow optimizations in generated Rust.

When you send a pull request:

1. Split the work into commits that each make one logical change. Reviewers
   read the branch diff, so commits are not squashed for review.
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
