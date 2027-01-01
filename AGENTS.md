# Agent guidelines

- Never commit planning documents or scratch files.
- Review the change and fix findings before every push.
- Split work into Conventional Commits that each make one logical change. Keep them separate during review; PRs are squashed on merge.
- Use comments and docstrings only to explain what the code cannot express or to satisfy tooling requirements.
- Update the documentation in the same pull request as the change that makes it stale. Edit or prune existing text before adding more, and add a new page only when no existing one fits. State each fact in one place and link to it from the others. Keep user docs focused on durable concepts; track temporary gaps and unimplemented edge cases in GitHub issues instead of listing them in `docs/`.
- Put a new rule in the first place that fits: a lint or a test whose failure message explains the fix, then the document for that kind of work, then this file if it applies to most changes.

## Design principles

- Rely on ty and ruff for correctness instead of reimplementing what they prove. Reject code that ty cannot type, except where a documented runtime check narrows a dynamic value before use. Never fall back to untyped operations in native code.
- Around a gap in ty, reject broadly instead of re-deriving types or control flow. Fix the gap upstream when a small change allows it, and pin it with a test that fails once ty closes it.
- Use existing workspace code or an established, maintained crate for nontrivial functionality before writing our own.
- For each supported construct, on every supported release:
  - Match the results that the Python documentation guarantees.
  - Raise the type of exception CPython raises, at the same point. Word each message one way for every release instead of copying CPython's wording.
  - Where the documentation leaves a result unspecified, such as set iteration order or `str` hashes, use the smallest and fastest native behavior.
  - Where it permits several outcomes, such as which error a call with several invalid arguments reports, follow CPython.
  - Test against CPython, without depending on unspecified results.
- When a native feature gives wrong results and cannot be fixed right away, reject it in the strict gate, so that the program uses the fallback, until it is fixed.
- Pay for a dynamic feature only in programs that use it. Typed code keeps direct field access and calls.
- Keep reference counting and interior mutability inside runtime types. Generated code never names the standard library's `Rc`, `Cell` or `RefCell`, so that a threaded runtime can replace them.
- Hold no borrow of a Python value while user code may run, including `__eq__`, `__hash__` and `__del__`. Follow the [mutable-value ownership contract](docs/internals/ownership.md) when changing container storage, aliasing or borrows.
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
- Run `cargo xtask codegen` after changing the `Cargo.toml` of `ferropy-runtime`, `ferropy-cpython` or `ferropy-host`.
- Run the checks in [`CONTRIBUTING.md`](CONTRIBUTING.md#running-checks) before pushing.

## Testing

Before adding or changing a test, read [Writing tests](CONTRIBUTING.md#writing-tests) for where it goes and which helper and snapshot style to use.
