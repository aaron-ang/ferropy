# Agent guidelines

- Keep temporary planning documents in `/tmp` and never commit them.
- Work in the main checkout. If an agent needs a worktree, branch from the current HEAD.
- Review decisions inline and resolve disagreements before proceeding.
- Review the code and fix findings before every push.

## Rust conventions

- Separate standard library, external crate and project imports with blank lines, in that order. Let rustfmt sort each group.
- Import types directly and call functions through their module. Keep qualified paths where names collide.
- Use `anyhow::Result` for application errors and typed errors for domain decisions. Add context at the boundary where a failure becomes actionable.
- Keep implementation details private. Document public items and include an Errors section for fallible functions.
- Keep orchestration in a module's root file and put each concern in its own submodule.
- Run the checks CI runs before pushing. Review intentional snapshot changes before accepting them.
