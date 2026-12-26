# Agent guidelines

- Never commit planning documents or scratch files.
- Review the change and fix findings before every push.
- Split work into commits that each make one logical change. Keep them separate during review; PRs are squashed on merge.
- Use comments and docstrings only to explain what the code cannot express or to satisfy tooling requirements.
- Update the documentation in the same pull request as the change that makes it stale. Edit or prune existing text before adding more, and add a new page only when no existing one fits. State each fact in one place and link to it from the others.

## Design principles

- Rely on ty and ruff for correctness instead of reimplementing what they prove. Reject code that ty cannot type, except where a documented runtime check narrows a dynamic value before use. Never fall back to untyped operations in native code.
- Use existing workspace code or an established, maintained crate for nontrivial functionality before writing our own.
- For each supported construct, on every supported release:
  - Match the results that the Python documentation guarantees.
  - Raise the type of exception CPython raises, at the same point. Word each message one way for every release instead of copying CPython's wording.
  - Where the documentation leaves a result unspecified, such as set iteration order or `str` hashes, use the smallest and fastest native behavior.
  - Where it permits several outcomes, such as which error a call with several invalid arguments reports, follow CPython.
  - Test against CPython, without depending on unspecified results.
- Pay for a dynamic feature only in programs that use it. Typed code keeps direct field access and calls.
- Keep reference counting and interior mutability inside runtime types. Generated code never names the standard library's `Rc`, `Cell` or `RefCell`, so that a threaded runtime can replace them.
- Hold no borrow of a Python value while user code may run, including `__eq__`, `__hash__` and `__del__`.
- Report every rejection from the strict gate. Name the construct, build the message with the shared helper, and keep issue numbers out of messages. Treat any other emitter failure as an internal error.
- Keep the runtime crate independent of the transpiler: it never depends on ty, ruff, salsa or PyO3. The transpiler embeds the runtime, and generated code depends on that embedded copy.
- Target production code that leans on third-party packages and the standard library. Prefer reusable primitives, such as dunders and protocols, over per-function special cases.
- Grow the native Rust runtime; the CPython fallback is a bridge. Prefer designs whose CPython-side parts the Rust runtime can later replace.
- Measure before adding complexity. Derive thresholds or use algorithms without tuning constants instead of hardcoding them.
- Before the first release, break public APIs freely when it makes the code cleaner.

## Rust conventions

- Separate standard library, external crate and project imports with blank lines, in that order. Let rustfmt sort each group.
- Import types directly and call functions through their module. Keep qualified paths where names collide.
- Use `anyhow::Result` for application errors and typed errors for domain decisions. Add context at the boundary where a failure becomes actionable.
- Keep implementation details private. Document public items and include an Errors section for fallible functions.
- Keep orchestration in a module's root file and put each concern in its own submodule.
- Run the checks in [`CONTRIBUTING.md`](CONTRIBUTING.md#running-checks) before pushing. Review intentional snapshot changes before accepting them.

## Testing

### Placement

- Test library internals in unit tests beside the code, in `src/<module>/tests.rs`. Test the CLI from `crates/ferropy/tests`, with one binary per area. Add a module to an existing binary before adding a binary.
- Share integration test helpers through `tests/support` once a second binary needs them, or when they run the CLI or another process. Check the index in `support/mod.rs` before writing one. A helper for one area stays in that area's binary.
- Let `tests/conventions.rs` check what it can: releases come from `per_release!`, CPython starts through `support::cpython`, snapshots take their test's name, and unit tests live beside their module. Extend it when a new shortcut lets tests drift.

### Comparing with CPython

- Compare on every supported release. Generate per-release tests with `support::per_release!` and start CPython with `support::cpython`.
- In codegen, choose the helper by what the program does:
  - `differential::compare(program)` for behavior.
  - `compare_unordered` when the program prints sets.
  - `compare_error` for errors. It compares stdout, the exit status and the exception type.
- Depend on no other external program except the Rust toolchain. The C ABI integration test may also use the existing platform C compiler, and macOS tests may use `codesign`.

### Snapshots

- Give each file snapshot its own test and let insta name it after the test.
- Snapshot generated Rust with `assert_translation!(program)` only where its shape matters and the output cannot show it, such as a clone, a borrow or a skipped check. Give a new snapshot only the few lines that need it.
- Pin strict-gate rejection reports with inline snapshots. One test may hold several related ones, since `cargo insta test` reports every mismatch.
- Check other output for a fragment with `contains` when it holds temporary paths, tracebacks or the release, and say why in a comment.

### Python sources

- Write multi-line sources with `indoc!` or `formatdoc!`, and keep `"\n"` for one-line sources.
- Move a long single-module program to `tests/fixtures/<name>.py` and load it with `include_str!`. Move a program with several modules, or one that other tools read, to `tests/fixtures/<name>/` and load it with `Program::fixture`.
