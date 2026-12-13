# Agent guidelines

- Keep temporary planning documents in `/tmp` and never commit them.
- Work in the main checkout. If an agent needs a worktree, branch from the current HEAD.
- Review decisions inline and resolve disagreements before proceeding.
- Review the code and fix findings before every push.

## Rust conventions

- Separate standard library, external crate and project imports with blank lines, in that order. Let rustfmt sort each group.
- Import types directly and call functions through their module, such as `analysis::open`. Keep qualified paths where names collide, such as ty's database traits.
- Use `anyhow::Result` for application errors and typed errors for domain decisions. Add context at the boundary where a failure becomes actionable.
- Keep implementation details private. Document public items and include an Errors section for fallible functions.
- Keep emitter orchestration in `crates/ferropy/src/codegen.rs`. Put function handling, local bindings, statements, expressions and loops in their corresponding submodules.
- Follow the checks in `.github/workflows/ci.yml`. Review intentional snapshot changes before accepting them.
