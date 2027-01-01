//! HIR-level `try`/`finally`/`with` unwind and loop-exit analysis.
//!
//! Computes block exit summaries (`breaks`, `continues`, `returns`,
//! `exits_from_else`), per-loop label requirements, and per-statement exit
//! routing directly on [`HirBody`] using `la_arena::ArenaMap`, so codegen can
//! emit `rt::Exit` and loop-label routing directly without re-parsing Rust
//! `TokenStream`s for `break`, `continue`, or `return Ok(...)`.

use la_arena::ArenaMap;

use super::body::{BlockId, HirBody, HirStmt, StmtId};

/// Summary of control-flow exits leaving a [`HirBlock`](super::body::HirBlock).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "four independent control-flow exit flags"
)]
pub(crate) struct BlockExits {
    /// Whether this block breaks out of its enclosing loop (not a nested loop).
    pub(crate) breaks: bool,
    /// Whether this block continues its enclosing loop (not a nested loop).
    pub(crate) continues: bool,
    /// Whether this block executes a `return` statement.
    pub(crate) returns: bool,
    /// Whether the `else` clause of a nested loop in this block breaks or
    /// continues the enclosing loop.
    pub(crate) exits_from_else: bool,
}

impl BlockExits {
    fn union_with(&mut self, other: Self) {
        self.breaks |= other.breaks;
        self.continues |= other.continues;
        self.returns |= other.returns;
        self.exits_from_else |= other.exits_from_else;
    }
}

/// Precomputed unwind and label requirements for a `for` or `while` loop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent loop exit and label-crossing flags"
)]
pub(crate) struct LoopUnwind {
    /// Whether the loop body breaks out of this loop.
    pub(crate) breaks: bool,
    /// Whether the loop body continues this loop.
    pub(crate) continues: bool,
    /// Whether an inner loop's `else` clause breaks or continues this loop.
    pub(crate) exits_from_else: bool,
    /// Whether a `break` targeting this loop crosses a `try` or `with` block.
    pub(crate) breaks_across_block: bool,
    /// Whether a `continue` targeting this loop crosses a `try` or `with` block.
    pub(crate) continues_across_block: bool,
}

/// Kind of exit routed through a `finally` or `with` block's `rt::Exit`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitKind {
    Return,
    Break,
    Continue,
    Raise,
}

/// Precomputed routing target for a `return`, `break`, `continue`, or `raise`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExitTarget<'a> {
    /// Direct emission (`return Ok(...)`, `break`, `continue`, `return Err(...)`).
    Direct,
    /// `raise` inside a `try` clause with handlers -> `break 'tryN error`.
    Try { try_stmt: StmtId<'a> },
    /// Exit crossing a `finally` or `with` -> `break 'finallyN rt::Exit::...`.
    Finally { owner: StmtId<'a>, kind: ExitKind },
    /// `break` or `continue` crossing a `try` block to an enclosing loop.
    Loop { loop_stmt: StmtId<'a> },
}

/// Arena-indexed unwind facts for a [`HirBody`].
#[derive(Clone, Debug, Default)]
pub(crate) struct HirUnwind<'a> {
    blocks: ArenaMap<BlockId<'a>, BlockExits>,
    loops: ArenaMap<StmtId<'a>, LoopUnwind>,
    exits: ArenaMap<StmtId<'a>, ExitTarget<'a>>,
}

impl<'a> HirUnwind<'a> {
    /// Analyze all blocks, loops, and exit statements in `body`.
    pub(crate) fn analyze(body: &HirBody<'a>) -> Self {
        let mut analyzer = Analyzer {
            body,
            frames: Vec::new(),
            unwind: Self::default(),
        };
        analyzer.visit_block(body.entry());
        analyzer.unwind
    }

    pub(crate) fn block(&self, id: BlockId<'a>) -> BlockExits {
        self.blocks.get(id).copied().unwrap_or_default()
    }

    pub(crate) fn loop_info(&self, stmt: StmtId<'a>) -> LoopUnwind {
        self.loops.get(stmt).copied().unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn exit_target(&self, stmt: StmtId<'a>) -> Option<ExitTarget<'a>> {
        self.exits.get(stmt).copied()
    }
}

enum Frame<'a> {
    Loop {
        stmt: StmtId<'a>,
        breaks_across_block: bool,
        continues_across_block: bool,
    },
    Try {
        stmt: StmtId<'a>,
    },
    Block,
    Finally {
        owner: StmtId<'a>,
    },
}

struct Analyzer<'b, 'a> {
    body: &'b HirBody<'a>,
    frames: Vec<Frame<'a>>,
    unwind: HirUnwind<'a>,
}

impl<'a> Analyzer<'_, 'a> {
    fn visit_block(&mut self, id: BlockId<'a>) -> BlockExits {
        let mut exits = BlockExits::default();
        let stmts = self.body.block(id).stmts.clone();
        for stmt_id in stmts {
            let stmt_exits = self.visit_stmt(stmt_id);
            exits.union_with(stmt_exits);
        }
        self.unwind.blocks.insert(id, exits);
        exits
    }

    fn visit_stmt(&mut self, stmt_id: StmtId<'a>) -> BlockExits {
        match &self.body.stmt(stmt_id).kind {
            HirStmt::Return { .. } => {
                let target = self.route_return();
                self.unwind.exits.insert(stmt_id, target);
                BlockExits {
                    returns: true,
                    ..BlockExits::default()
                }
            }
            HirStmt::Break => {
                let target = self.route_loop_exit(true);
                self.unwind.exits.insert(stmt_id, target);
                BlockExits {
                    breaks: true,
                    ..BlockExits::default()
                }
            }
            HirStmt::Continue => {
                let target = self.route_loop_exit(false);
                self.unwind.exits.insert(stmt_id, target);
                BlockExits {
                    continues: true,
                    ..BlockExits::default()
                }
            }
            HirStmt::Raise { .. } => {
                let target = self.route_raise();
                self.unwind.exits.insert(stmt_id, target);
                BlockExits::default()
            }
            HirStmt::If {
                body, elif_else, ..
            } => {
                let body = *body;
                let branches: Vec<_> = elif_else.iter().map(|branch| branch.body).collect();
                let mut exits = self.visit_block(body);
                for branch in branches {
                    exits.union_with(self.visit_block(branch));
                }
                exits
            }
            HirStmt::While { body, orelse, .. } | HirStmt::For { body, orelse, .. } => {
                self.visit_loop(stmt_id, *body, *orelse)
            }
            HirStmt::Try {
                is_star,
                body,
                handlers,
                orelse,
                finalbody,
                raw,
            } => {
                let is_star = *is_star;
                let body = *body;
                let handler_bodies: Vec<_> = handlers.iter().map(|h| h.body).collect();
                let orelse = *orelse;
                let finalbody = *finalbody;
                let has_finally = !raw.finalbody.is_empty();
                self.visit_try(
                    stmt_id,
                    is_star,
                    body,
                    &handler_bodies,
                    orelse,
                    finalbody,
                    has_finally,
                )
            }
            HirStmt::With { items, body, .. } => {
                let has_items = !items.is_empty();
                let body = *body;
                if has_items {
                    self.frames.push(Frame::Finally { owner: stmt_id });
                }
                let exits = self.visit_block(body);
                if has_items {
                    self.frames.pop();
                }
                exits
            }
            HirStmt::Match { cases, .. } => {
                let case_bodies: Vec<_> = cases.iter().map(|case| case.body).collect();
                let mut exits = BlockExits::default();
                for case_body in case_bodies {
                    exits.union_with(self.visit_block(case_body));
                }
                exits
            }
            _ => BlockExits::default(),
        }
    }

    fn visit_loop(
        &mut self,
        stmt_id: StmtId<'a>,
        body: BlockId<'a>,
        orelse: BlockId<'a>,
    ) -> BlockExits {
        self.frames.push(Frame::Loop {
            stmt: stmt_id,
            breaks_across_block: false,
            continues_across_block: false,
        });
        let body_exits = self.visit_block(body);
        let Some(Frame::Loop {
            breaks_across_block,
            continues_across_block,
            ..
        }) = self.frames.pop()
        else {
            unreachable!("loop frame was just pushed")
        };
        self.unwind.loops.insert(
            stmt_id,
            LoopUnwind {
                breaks: body_exits.breaks,
                continues: body_exits.continues,
                exits_from_else: body_exits.exits_from_else,
                breaks_across_block,
                continues_across_block,
            },
        );
        // The `else` clause runs outside this loop, so its `break`/`continue`
        // target the enclosing loop.
        let orelse_exits = self.visit_block(orelse);
        BlockExits {
            breaks: orelse_exits.breaks,
            continues: orelse_exits.continues,
            returns: body_exits.returns || orelse_exits.returns,
            exits_from_else: orelse_exits.breaks || orelse_exits.continues,
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "clause block ids of a HirStmt::Try"
    )]
    fn visit_try(
        &mut self,
        stmt_id: StmtId<'a>,
        is_star: bool,
        body: BlockId<'a>,
        handler_bodies: &[BlockId<'a>],
        orelse: BlockId<'a>,
        finalbody: BlockId<'a>,
        has_finally: bool,
    ) -> BlockExits {
        let mut exits = BlockExits::default();
        if has_finally {
            self.frames.push(Frame::Finally { owner: stmt_id });
        }
        let has_handlers = !handler_bodies.is_empty();
        if has_handlers {
            self.frames.push(Frame::Try { stmt: stmt_id });
            exits.union_with(self.visit_block(body));
            self.frames.pop();

            for &handler_body in handler_bodies {
                let frame = if is_star {
                    Frame::Try { stmt: stmt_id }
                } else {
                    Frame::Block
                };
                self.frames.push(frame);
                exits.union_with(self.visit_block(handler_body));
                self.frames.pop();
            }

            self.frames.push(Frame::Block);
            exits.union_with(self.visit_block(orelse));
            self.frames.pop();
        } else {
            exits.union_with(self.visit_block(body));
            exits.union_with(self.visit_block(orelse));
        }
        if has_finally {
            self.frames.pop();
            // The early copy of `finally` runs inside `'nextN: { ... }`, so a
            // `break` or `continue` in `finally` crosses that labeled block.
            self.frames.push(Frame::Block);
            exits.union_with(self.visit_block(finalbody));
            self.frames.pop();
        }
        exits
    }

    fn route_return(&self) -> ExitTarget<'a> {
        self.frames
            .iter()
            .rev()
            .find_map(|frame| match frame {
                Frame::Finally { owner } => Some(ExitTarget::Finally {
                    owner: *owner,
                    kind: ExitKind::Return,
                }),
                _ => None,
            })
            .unwrap_or(ExitTarget::Direct)
    }

    fn route_raise(&self) -> ExitTarget<'a> {
        self.frames
            .iter()
            .rev()
            .find_map(|frame| match frame {
                Frame::Try { stmt } => Some(ExitTarget::Try { try_stmt: *stmt }),
                Frame::Finally { owner } => Some(ExitTarget::Finally {
                    owner: *owner,
                    kind: ExitKind::Raise,
                }),
                Frame::Loop { .. } | Frame::Block => None,
            })
            .unwrap_or(ExitTarget::Direct)
    }

    fn route_loop_exit(&mut self, is_break: bool) -> ExitTarget<'a> {
        let mut target = None;
        let mut crossed = false;
        for frame in self.frames.iter_mut().rev() {
            match frame {
                Frame::Finally { owner } => {
                    crossed = true;
                    target.get_or_insert(ExitTarget::Finally {
                        owner: *owner,
                        kind: if is_break {
                            ExitKind::Break
                        } else {
                            ExitKind::Continue
                        },
                    });
                }
                Frame::Try { .. } | Frame::Block => {
                    crossed = true;
                }
                Frame::Loop {
                    stmt,
                    breaks_across_block,
                    continues_across_block,
                } => {
                    if crossed {
                        if is_break {
                            *breaks_across_block = true;
                        } else {
                            *continues_across_block = true;
                        }
                    }
                    return target.unwrap_or(if crossed {
                        ExitTarget::Loop { loop_stmt: *stmt }
                    } else {
                        ExitTarget::Direct
                    });
                }
            }
        }
        target.unwrap_or(ExitTarget::Direct)
    }
}

#[cfg(test)]
mod tests;
