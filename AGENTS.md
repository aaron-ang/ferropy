# Agent guidelines

- Keep temporary planning documents in `/tmp` and never commit them.
- Work in the main checkout. If an agent needs a worktree, branch from the current HEAD.
- Review decisions inline and resolve disagreements before proceeding.
- Review the code and fix findings before every push.
- Split work into commits that each make one logical change and build and pass tests on their own. Review the branch diff instead of squashing commits for review.

## Design principles

- Rely on ty and ruff for correctness instead of reimplementing what they prove. When ty cannot prove a construct safe, reject it rather than emulate CPython at runtime.
- Match CPython exactly. Give every supported construct a differential test on every supported Python release.
- Report every rejection from the strict gate. Name the construct, build the message with the shared helper, and keep issue numbers out of messages. Treat any other emitter failure as an internal error.
- Keep the runtime crate independent of the transpiler: it never depends on ty, ruff, salsa or PyO3. The transpiler embeds the runtime, and generated code depends on that embedded copy.
- Measure before adding complexity. Derive thresholds or use algorithms without tuning constants instead of hardcoding them.
- Before the first release, break public APIs freely when it makes the code cleaner.

## Rust conventions

- Separate standard library, external crate and project imports with blank lines, in that order. Let rustfmt sort each group.
- Import types directly and call functions through their module. Keep qualified paths where names collide.
- Use `anyhow::Result` for application errors and typed errors for domain decisions. Add context at the boundary where a failure becomes actionable.
- Keep implementation details private. Document public items and include an Errors section for fallible functions.
- Keep orchestration in a module's root file and put each concern in its own submodule.
- Run the checks CI runs before pushing. Review intentional snapshot changes before accepting them.
