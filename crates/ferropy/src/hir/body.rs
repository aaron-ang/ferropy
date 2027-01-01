//! Structured, arena-backed body HIR (`HirBody`, `HirStmt`, `HirExpr`).
//!
//! Lowers module and function statement bodies once into explicit control-flow
//! blocks and typed statement/expression nodes backed by `la-arena` arenas.
//! Designed so Rust emission (`codegen/`) and HIR passes (`hir::unwind`,
//! `hir::ownership`) operate directly on `HirBody` without re-walking raw AST
//! statements.

use la_arena::{Arena, Idx};
use ruff_python_ast::{
    ExceptHandler, ExceptHandlerExceptHandler, Expr, ExprAttribute, ExprAwait, ExprCall, ExprName,
    ExprSubscript, ExprYield, ExprYieldFrom, Operator, Pattern, Stmt, StmtAnnAssign, StmtAssert,
    StmtAssign, StmtAugAssign, StmtClassDef, StmtFor, StmtFunctionDef, StmtIf, StmtMatch,
    StmtRaise, StmtTry, StmtWhile, StmtWith,
};
use ruff_text_size::{Ranged, TextRange};

use super::{resolve::Context, unwind::HirUnwind};
use crate::analysis::{
    self,
    aliases::{self, TypeName},
    flow,
};
use crate::rust_type::RustType;
use crate::syntax;

/// Typed index into [`HirBody::stmts`].
pub(crate) type StmtId<'a> = Idx<HirStmtNode<'a>>;

/// Typed index into [`HirBody::exprs`].
pub(crate) type ExprId<'a> = Idx<HirExprNode<'a>>;

/// Typed index into [`HirBody::blocks`].
pub(crate) type BlockId<'a> = Idx<HirBlock<'a>>;

/// A lowered sequence of reachable statements with precomputed control-flow facts.
#[derive(Clone, Debug)]
pub(crate) struct HirBlock<'a> {
    pub(crate) stmts: Vec<StmtId<'a>>,
    /// Whether the original Python block always diverges (returns, raises, breaks, etc.).
    pub(crate) diverges: bool,
    /// Whether unreachable statements were pruned in a way that requires an
    /// explicit trailing divergence marker in Rust.
    pub(crate) skipped_unreachable: bool,
}

/// Arena-backed body HIR for a module or function.
#[derive(Clone)]
pub(crate) struct HirBody<'a> {
    entry: BlockId<'a>,
    blocks: Arena<HirBlock<'a>>,
    stmts: Arena<HirStmtNode<'a>>,
    exprs: Arena<HirExprNode<'a>>,
    has_try: bool,
    unwind: HirUnwind<'a>,
}

impl<'a> HirBody<'a> {
    /// Lower a Python statement slice into a structured [`HirBody`].
    pub(crate) fn lower(ctx: &Context<'_, '_>, body: &'a [Stmt]) -> Self {
        let mut builder = Builder {
            ctx,
            blocks: Arena::new(),
            stmts: Arena::new(),
            exprs: Arena::new(),
            has_try: false,
        };
        let entry = builder.lower_block(body);
        let mut hir = Self {
            entry,
            blocks: builder.blocks,
            stmts: builder.stmts,
            exprs: builder.exprs,
            has_try: builder.has_try,
            unwind: HirUnwind::default(),
        };
        hir.unwind = HirUnwind::analyze(&hir);
        hir
    }

    pub(crate) fn entry(&self) -> BlockId<'a> {
        self.entry
    }

    pub(crate) fn block(&self, id: BlockId<'a>) -> &HirBlock<'a> {
        &self.blocks[id]
    }

    pub(crate) fn stmt(&self, id: StmtId<'a>) -> &HirStmtNode<'a> {
        &self.stmts[id]
    }

    pub(crate) fn expr(&self, id: ExprId<'a>) -> &HirExprNode<'a> {
        &self.exprs[id]
    }

    pub(crate) fn unwind(&self) -> &HirUnwind<'a> {
        &self.unwind
    }

    #[allow(dead_code)] // Consumed by unit tests and future HIR passes.
    pub(crate) fn has_try(&self) -> bool {
        self.has_try
    }
}

/// A lowered statement node in [`HirBody`].
#[derive(Clone)]
pub(crate) struct HirStmtNode<'a> {
    pub(crate) range: TextRange,
    pub(crate) kind: HirStmt<'a>,
    /// Original AST statement, kept for gated-range / diagnostic checks.
    pub(crate) ast: &'a Stmt,
}

/// An `elif` or `else` branch of a [`HirStmt::If`].
#[derive(Clone, Debug)]
pub(crate) struct HirElifElse<'a> {
    pub(crate) test: Option<ExprId<'a>>,
    pub(crate) body: BlockId<'a>,
}

/// An `except` or `except*` handler of a [`HirStmt::Try`].
#[derive(Clone)]
pub(crate) struct HirExceptHandler<'a> {
    #[allow(dead_code)] // Retained for Phase 5 / handler lowering.
    pub(crate) type_: Option<ExprId<'a>>,
    #[allow(dead_code)] // Retained for Phase 5 / handler lowering.
    pub(crate) name: Option<String>,
    pub(crate) body: BlockId<'a>,
    pub(crate) raw: &'a ExceptHandlerExceptHandler,
}

/// One context-manager item in a [`HirStmt::With`].
#[derive(Clone, Debug)]
#[allow(dead_code)] // Retained for Phase 5 / with-item lowering.
pub(crate) struct HirWithItem<'a> {
    pub(crate) context_expr: ExprId<'a>,
    pub(crate) optional_vars: Option<ExprId<'a>>,
}

/// One `case` arm of a [`HirStmt::Match`].
#[derive(Clone)]
pub(crate) struct HirMatchCase<'a> {
    pub(crate) pattern: &'a Pattern,
    pub(crate) guard: Option<ExprId<'a>>,
    pub(crate) body: BlockId<'a>,
}

/// Classification of a standalone expression statement (`Stmt::Expr`).
#[derive(Clone)]
pub(crate) enum HirExprStmtKind<'a> {
    /// Docstring, literal string, or `...` — emits no runtime code.
    Inert,
    /// Call or `await` expression statement.
    CallOrAwait,
    /// Walrus (`:=`) expression statement.
    Named {
        target: ExprId<'a>,
        value: ExprId<'a>,
    },
    /// `yield` statement.
    Yield(&'a ExprYield),
    /// `yield from` statement.
    YieldFrom(&'a ExprYieldFrom),
    /// Any other expression statement (unsupported).
    Other,
}

/// Explicit control-flow and statement kinds in [`HirBody`].
#[derive(Clone)]
#[allow(dead_code)] // Some fields are lowered for Phase 5 (unwind / ownership CFG).
pub(crate) enum HirStmt<'a> {
    Assign {
        targets: Vec<ExprId<'a>>,
        value: ExprId<'a>,
        raw: &'a StmtAssign,
    },
    AnnAssign {
        target: ExprId<'a>,
        annotation: ExprId<'a>,
        value: Option<ExprId<'a>>,
        raw: &'a StmtAnnAssign,
    },
    AugAssign {
        target: ExprId<'a>,
        op: Operator,
        value: ExprId<'a>,
        raw: &'a StmtAugAssign,
    },
    Delete {
        targets: Vec<ExprId<'a>>,
    },
    If {
        test: ExprId<'a>,
        body: BlockId<'a>,
        elif_else: Vec<HirElifElse<'a>>,
        raw: &'a StmtIf,
    },
    While {
        test: ExprId<'a>,
        body: BlockId<'a>,
        orelse: BlockId<'a>,
        raw: &'a StmtWhile,
    },
    For {
        is_async: bool,
        target: ExprId<'a>,
        iter: ExprId<'a>,
        body: BlockId<'a>,
        orelse: BlockId<'a>,
        raw: &'a StmtFor,
    },
    Try {
        is_star: bool,
        body: BlockId<'a>,
        handlers: Vec<HirExceptHandler<'a>>,
        orelse: BlockId<'a>,
        finalbody: BlockId<'a>,
        raw: &'a StmtTry,
    },
    With {
        is_async: bool,
        items: Vec<HirWithItem<'a>>,
        body: BlockId<'a>,
        raw: &'a StmtWith,
    },
    Match {
        subject: ExprId<'a>,
        cases: Vec<HirMatchCase<'a>>,
        exhaustive: bool,
        raw: &'a StmtMatch,
    },
    Return {
        value: Option<ExprId<'a>>,
    },
    Raise {
        exc: Option<ExprId<'a>>,
        cause: Option<ExprId<'a>>,
        raw: &'a StmtRaise,
    },
    Assert {
        test: ExprId<'a>,
        msg: Option<ExprId<'a>>,
        raw: &'a StmtAssert,
    },
    Break,
    Continue,
    Pass,
    Global,
    Nonlocal,
    Import {
        raw: &'a Stmt,
    },
    FunctionDef {
        raw: &'a StmtFunctionDef,
    },
    ClassDef {
        raw: &'a StmtClassDef,
    },
    TypeAlias {
        name: &'a ExprName,
        value: Option<ExprId<'a>>,
    },
    Expr {
        kind: HirExprStmtKind<'a>,
        value: ExprId<'a>,
    },
    Unsupported,
}

/// Lowered statement-level expression node in [`HirBody`].
#[derive(Clone)]
#[allow(dead_code)] // `range`, `ty`, and `kind` support both codegen and Phase 5 CFG passes.
pub(crate) struct HirExprNode<'a> {
    pub(crate) range: TextRange,
    pub(crate) ty: Option<RustType>,
    pub(crate) kind: HirExprKind<'a>,
    pub(crate) ast: &'a Expr,
}

/// High-level classification of a lowered statement-level expression.
#[derive(Clone)]
#[allow(dead_code)] // Prepared for codegen dispatch and Phase 5 CFG/ownership analysis.
pub(crate) enum HirExprKind<'a> {
    Name(&'a ExprName),
    Attribute(&'a ExprAttribute),
    Subscript(&'a ExprSubscript),
    BoolLiteral(bool),
    Call(&'a ExprCall),
    Await(&'a ExprAwait),
    Yield(&'a ExprYield),
    YieldFrom(&'a ExprYieldFrom),
    Named {
        target: ExprId<'a>,
        value: ExprId<'a>,
    },
    Other,
}

struct Builder<'a, 'b, 'db> {
    ctx: &'b Context<'b, 'db>,
    blocks: Arena<HirBlock<'a>>,
    stmts: Arena<HirStmtNode<'a>>,
    exprs: Arena<HirExprNode<'a>>,
    has_try: bool,
}

impl<'a> Builder<'a, '_, '_> {
    fn alloc_expr(&mut self, expr: &'a Expr) -> ExprId<'a> {
        let ty = self.ctx.ty(expr).ok();
        let kind = match expr {
            Expr::Name(name) => HirExprKind::Name(name),
            Expr::Attribute(attr) => HirExprKind::Attribute(attr),
            Expr::Subscript(sub) => HirExprKind::Subscript(sub),
            Expr::BooleanLiteral(lit) => HirExprKind::BoolLiteral(lit.value),
            Expr::Call(call) => HirExprKind::Call(call),
            Expr::Await(awaited) => HirExprKind::Await(awaited),
            Expr::Yield(item) => HirExprKind::Yield(item),
            Expr::YieldFrom(delegation) => HirExprKind::YieldFrom(delegation),
            Expr::Named(named) => {
                let target = self.alloc_expr(&named.target);
                let value = self.alloc_expr(&named.value);
                HirExprKind::Named { target, value }
            }
            _ => HirExprKind::Other,
        };
        self.exprs.alloc(HirExprNode {
            range: expr.range(),
            ty,
            kind,
            ast: expr,
        })
    }

    fn alloc_stmt(&mut self, stmt: &'a Stmt, kind: HirStmt<'a>) -> StmtId<'a> {
        self.stmts.alloc(HirStmtNode {
            range: stmt.range(),
            kind,
            ast: stmt,
        })
    }

    fn lower_block(&mut self, body: &'a [Stmt]) -> BlockId<'a> {
        let reachable = analysis::reachable(self.ctx.model, body);
        let diverges = flow::diverges(self.ctx.model, body);
        let skipped_unreachable = reachable.is_empty() && !body.is_empty()
            || diverges && !flow::diverges(self.ctx.model, reachable.iter().copied());
        let stmts = reachable
            .into_iter()
            .map(|stmt| self.lower_stmt(stmt))
            .collect();
        self.blocks.alloc(HirBlock {
            stmts,
            diverges,
            skipped_unreachable,
        })
    }

    fn lower_stmt(&mut self, stmt: &'a Stmt) -> StmtId<'a> {
        if let Some(TypeName { name, value }) = aliases::type_name(self.ctx.model, stmt) {
            let value = value.map(|expr| self.alloc_expr(expr));
            return self.alloc_stmt(stmt, HirStmt::TypeAlias { name, value });
        }
        let kind = match stmt {
            Stmt::Assign(assign) => {
                let targets = assign
                    .targets
                    .iter()
                    .map(|target| self.alloc_expr(target))
                    .collect();
                let value = self.alloc_expr(&assign.value);
                HirStmt::Assign {
                    targets,
                    value,
                    raw: assign,
                }
            }
            Stmt::AnnAssign(assign) => {
                let target = self.alloc_expr(&assign.target);
                let annotation = self.alloc_expr(&assign.annotation);
                let value = assign.value.as_deref().map(|expr| self.alloc_expr(expr));
                HirStmt::AnnAssign {
                    target,
                    annotation,
                    value,
                    raw: assign,
                }
            }
            Stmt::AugAssign(assign) => {
                let target = self.alloc_expr(&assign.target);
                let value = self.alloc_expr(&assign.value);
                HirStmt::AugAssign {
                    target,
                    op: assign.op,
                    value,
                    raw: assign,
                }
            }
            Stmt::Delete(delete) => {
                let targets = delete
                    .targets
                    .iter()
                    .map(|target| self.alloc_expr(target))
                    .collect();
                HirStmt::Delete { targets }
            }
            Stmt::If(branch) => self.lower_if(branch),
            Stmt::While(loop_stmt) => HirStmt::While {
                test: self.alloc_expr(&loop_stmt.test),
                body: self.lower_block(&loop_stmt.body),
                orelse: self.lower_block(&loop_stmt.orelse),
                raw: loop_stmt,
            },
            Stmt::For(loop_stmt) => HirStmt::For {
                is_async: loop_stmt.is_async,
                target: self.alloc_expr(&loop_stmt.target),
                iter: self.alloc_expr(&loop_stmt.iter),
                body: self.lower_block(&loop_stmt.body),
                orelse: self.lower_block(&loop_stmt.orelse),
                raw: loop_stmt,
            },
            Stmt::Try(clauses) => self.lower_try(clauses),
            Stmt::With(with_stmt) => self.lower_with(with_stmt),
            Stmt::Match(match_stmt) => self.lower_match(match_stmt),
            Stmt::Return(ret) => HirStmt::Return {
                value: ret.value.as_deref().map(|expr| self.alloc_expr(expr)),
            },
            Stmt::Raise(raise) => HirStmt::Raise {
                exc: raise.exc.as_deref().map(|expr| self.alloc_expr(expr)),
                cause: raise.cause.as_deref().map(|expr| self.alloc_expr(expr)),
                raw: raise,
            },
            Stmt::Assert(assert) => HirStmt::Assert {
                test: self.alloc_expr(&assert.test),
                msg: assert.msg.as_deref().map(|expr| self.alloc_expr(expr)),
                raw: assert,
            },
            Stmt::Break(_) => HirStmt::Break,
            Stmt::Continue(_) => HirStmt::Continue,
            Stmt::Pass(_) => HirStmt::Pass,
            Stmt::Global(_) => HirStmt::Global,
            Stmt::Nonlocal(_) => HirStmt::Nonlocal,
            Stmt::Import(_) | Stmt::ImportFrom(_) => HirStmt::Import { raw: stmt },
            Stmt::FunctionDef(def) => HirStmt::FunctionDef { raw: def },
            Stmt::ClassDef(class) => HirStmt::ClassDef { raw: class },
            Stmt::Expr(expr_stmt) => self.lower_expr_stmt(&expr_stmt.value),
            _ => HirStmt::Unsupported,
        };
        self.alloc_stmt(stmt, kind)
    }

    fn lower_if(&mut self, branch: &'a StmtIf) -> HirStmt<'a> {
        let test = self.alloc_expr(&branch.test);
        let body = self.lower_block(&branch.body);
        let elif_else = branch
            .elif_else_clauses
            .iter()
            .map(|clause| HirElifElse {
                test: clause.test.as_ref().map(|expr| self.alloc_expr(expr)),
                body: self.lower_block(&clause.body),
            })
            .collect();
        HirStmt::If {
            test,
            body,
            elif_else,
            raw: branch,
        }
    }

    fn lower_try(&mut self, clauses: &'a StmtTry) -> HirStmt<'a> {
        self.has_try = true;
        let body = self.lower_block(&clauses.body);
        let handlers = clauses
            .handlers
            .iter()
            .map(|ExceptHandler::ExceptHandler(handler)| HirExceptHandler {
                type_: handler.type_.as_deref().map(|expr| self.alloc_expr(expr)),
                name: handler.name.as_ref().map(ToString::to_string),
                body: self.lower_block(&handler.body),
                raw: handler,
            })
            .collect();
        let orelse = self.lower_block(&clauses.orelse);
        let finalbody = self.lower_block(&clauses.finalbody);
        HirStmt::Try {
            is_star: clauses.is_star,
            body,
            handlers,
            orelse,
            finalbody,
            raw: clauses,
        }
    }

    fn lower_with(&mut self, with_stmt: &'a StmtWith) -> HirStmt<'a> {
        let items = with_stmt
            .items
            .iter()
            .map(|item| HirWithItem {
                context_expr: self.alloc_expr(&item.context_expr),
                optional_vars: item
                    .optional_vars
                    .as_deref()
                    .map(|expr| self.alloc_expr(expr)),
            })
            .collect();
        let body = self.lower_block(&with_stmt.body);
        HirStmt::With {
            is_async: with_stmt.is_async,
            items,
            body,
            raw: with_stmt,
        }
    }

    fn lower_match(&mut self, match_stmt: &'a StmtMatch) -> HirStmt<'a> {
        let subject = self.alloc_expr(&match_stmt.subject);
        let cases = match_stmt
            .cases
            .iter()
            .map(|case| HirMatchCase {
                pattern: &case.pattern,
                guard: case.guard.as_deref().map(|expr| self.alloc_expr(expr)),
                body: self.lower_block(&case.body),
            })
            .collect();
        HirStmt::Match {
            subject,
            cases,
            exhaustive: flow::exhaustive(match_stmt),
            raw: match_stmt,
        }
    }

    fn lower_expr_stmt(&mut self, expr: &'a Expr) -> HirStmt<'a> {
        let value = self.alloc_expr(expr);
        let kind = if syntax::inert(expr) {
            HirExprStmtKind::Inert
        } else if expr.is_call_expr() || expr.is_await_expr() {
            HirExprStmtKind::CallOrAwait
        } else if let HirExprKind::Named { target, value } = self.exprs[value].kind {
            HirExprStmtKind::Named { target, value }
        } else if let Expr::Yield(item) = expr {
            HirExprStmtKind::Yield(item)
        } else if let Expr::YieldFrom(delegation) = expr {
            HirExprStmtKind::YieldFrom(delegation)
        } else {
            HirExprStmtKind::Other
        };
        HirStmt::Expr { kind, value }
    }
}

#[cfg(test)]
mod tests;
