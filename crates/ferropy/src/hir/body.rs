//! Structured, arena-backed body HIR lowering into [`ferropy_hir::body`].

use la_arena::Arena;
use ruff_python_ast::{
    ExceptHandler, Expr, Pattern, Stmt, StmtIf, StmtMatch, StmtTry, StmtWith,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;

#[allow(unused_imports)]
pub(crate) use ferropy_hir::body::{
    BlockId, ExprId, HirBlock, HirBody, HirElifElse, HirExceptHandler, HirExpr, HirExprNode,
    HirExprStmtKind, HirMatchCase, HirStmt, HirStmtNode, HirWithItem, StmtId,
};

use super::{
    arena::NodeArena,
    expr, ops,
    resolve::Context,
    span::{Span, SpanExt},
};
use crate::analysis::{
    self,
    aliases::{self, TypeName},
    flow,
};
use crate::syntax;

/// Lower a Python statement slice into a structured [`HirBody`].
pub(crate) fn lower<'a>(
    ctx: &Context<'_, '_>,
    nodes_arena: &mut NodeArena<'a>,
    body: &'a [Stmt],
) -> HirBody {
    let mut builder = Builder {
        ctx,
        nodes_arena,
        blocks: Arena::new(),
        stmts: Arena::new(),
        exprs: Arena::new(),
        has_try: false,
    };
    let entry = builder.lower_block(body);
    HirBody::from_parts(
        entry,
        builder.blocks,
        builder.stmts,
        builder.exprs,
        builder.has_try,
    )
}

struct Builder<'a, 'b, 'db> {
    ctx: &'b Context<'b, 'db>,
    nodes_arena: &'b mut NodeArena<'a>,
    blocks: Arena<HirBlock>,
    stmts: Arena<HirStmtNode>,
    exprs: Arena<HirExprNode>,
    has_try: bool,
}

impl<'a> Builder<'a, '_, '_> {
    fn alloc_expr(&mut self, expr: &'a Expr) -> ExprId {
        expr::lower_expr(self.ctx, self.nodes_arena, &mut self.exprs, expr)
    }

    fn alloc_stmt(&mut self, stmt: &'a Stmt, kind: HirStmt) -> StmtId {
        self.stmts.alloc(HirStmtNode {
            range: Span::from_text_range(stmt.range()),
            kind,
            ast: self.nodes_arena.intern_stmt(stmt),
        })
    }

    fn lower_block(&mut self, body: &'a [Stmt]) -> BlockId {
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

    fn lower_stmt(&mut self, stmt: &'a Stmt) -> StmtId {
        if let Some(TypeName { name, value }) = aliases::type_name(self.ctx.model, stmt) {
            let value = value.map(|expr| self.alloc_expr(expr));
            let name = self.nodes_arena.intern_name(name);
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
                    raw: self.nodes_arena.intern_assign(assign),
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
                    raw: self.nodes_arena.intern_ann_assign(assign),
                }
            }
            Stmt::AugAssign(assign) => {
                let target = self.alloc_expr(&assign.target);
                let value = self.alloc_expr(&assign.value);
                HirStmt::AugAssign {
                    target,
                    op: ops::from_operator(assign.op),
                    value,
                    raw: self.nodes_arena.intern_aug_assign(assign),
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
                raw: self.nodes_arena.intern_while(loop_stmt),
            },
            Stmt::For(loop_stmt) => HirStmt::For {
                is_async: loop_stmt.is_async,
                target: self.alloc_expr(&loop_stmt.target),
                iter: self.alloc_expr(&loop_stmt.iter),
                body: self.lower_block(&loop_stmt.body),
                orelse: self.lower_block(&loop_stmt.orelse),
                raw: self.nodes_arena.intern_for(loop_stmt),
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
                raw: self.nodes_arena.intern_raise(raise),
            },
            Stmt::Assert(assert) => HirStmt::Assert {
                test: self.alloc_expr(&assert.test),
                msg: assert.msg.as_deref().map(|expr| self.alloc_expr(expr)),
                raw: self.nodes_arena.intern_assert(assert),
            },
            Stmt::Break(_) => HirStmt::Break,
            Stmt::Continue(_) => HirStmt::Continue,
            Stmt::Pass(_) => HirStmt::Pass,
            Stmt::Global(_) => HirStmt::Global,
            Stmt::Nonlocal(_) => HirStmt::Nonlocal,
            Stmt::Import(_) | Stmt::ImportFrom(_) => HirStmt::Import {
                raw: self.nodes_arena.intern_stmt(stmt),
            },
            Stmt::FunctionDef(def) => HirStmt::FunctionDef {
                name: def.name.to_string(),
                raw: self.nodes_arena.intern_function_def(def),
            },
            Stmt::ClassDef(class) => HirStmt::ClassDef {
                name: class.name.to_string(),
                raw: self.nodes_arena.intern_class_def(class),
            },
            Stmt::Expr(expr_stmt) => self.lower_expr_stmt(&expr_stmt.value),
            _ => HirStmt::Unsupported,
        };
        self.alloc_stmt(stmt, kind)
    }

    fn lower_if(&mut self, branch: &'a StmtIf) -> HirStmt {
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
            raw: self.nodes_arena.intern_if(branch),
        }
    }

    fn lower_try(&mut self, clauses: &'a StmtTry) -> HirStmt {
        self.has_try = true;
        let body = self.lower_block(&clauses.body);
        let handlers = clauses
            .handlers
            .iter()
            .map(|ExceptHandler::ExceptHandler(handler)| HirExceptHandler {
                type_: handler.type_.as_deref().map(|expr| self.alloc_expr(expr)),
                name: handler.name.as_ref().map(ToString::to_string),
                body: self.lower_block(&handler.body),
                raw: self.nodes_arena.intern_except_handler(handler),
            })
            .collect();
        let orelse = self.lower_block(&clauses.orelse);
        let finalbody = self.lower_block(&clauses.finalbody);
        HirStmt::Try {
            is_star: clauses.is_star,
            has_finally: !clauses.finalbody.is_empty(),
            body,
            handlers,
            orelse,
            finalbody,
            raw: self.nodes_arena.intern_try(clauses),
        }
    }

    fn lower_with(&mut self, with_stmt: &'a StmtWith) -> HirStmt {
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
            raw: self.nodes_arena.intern_with(with_stmt),
        }
    }

    fn lower_match(&mut self, match_stmt: &'a StmtMatch) -> HirStmt {
        let subject = self.alloc_expr(&match_stmt.subject);
        let cases = match_stmt
            .cases
            .iter()
            .map(|case| HirMatchCase {
                pattern: self.nodes_arena.intern_pattern(&case.pattern),
                bound_names: pattern_bound_names(&case.pattern),
                guard: case.guard.as_deref().map(|expr| self.alloc_expr(expr)),
                body: self.lower_block(&case.body),
            })
            .collect();
        HirStmt::Match {
            subject,
            cases,
            exhaustive: flow::exhaustive(match_stmt),
            raw: self.nodes_arena.intern_match(match_stmt),
        }
    }

    fn lower_expr_stmt(&mut self, expr: &'a Expr) -> HirStmt {
        let value = self.alloc_expr(expr);
        let kind = if syntax::inert(expr) {
            HirExprStmtKind::Inert
        } else if expr.is_call_expr() || expr.is_await_expr() {
            HirExprStmtKind::CallOrAwait
        } else if let HirExpr::Named { target, value, .. } = self.exprs[value].kind {
            HirExprStmtKind::Named { target, value }
        } else if let Expr::Yield(item) = expr {
            HirExprStmtKind::Yield(self.nodes_arena.intern_yield(item))
        } else if let Expr::YieldFrom(delegation) = expr {
            HirExprStmtKind::YieldFrom(self.nodes_arena.intern_yield_from(delegation))
        } else {
            HirExprStmtKind::Other
        };
        HirStmt::Expr { kind, value }
    }
}

fn pattern_bound_names(pattern: &Pattern) -> Vec<String> {
    struct Collector(Vec<String>);

    impl<'p> Visitor<'p> for Collector {
        fn visit_pattern(&mut self, pattern: &'p Pattern) {
            visitor::walk_pattern(self, pattern);
            match pattern {
                Pattern::MatchAs(pat) => {
                    if let Some(name) = &pat.name {
                        self.0.push(name.to_string());
                    }
                }
                Pattern::MatchStar(pat) => {
                    if let Some(name) = &pat.name {
                        self.0.push(name.to_string());
                    }
                }
                Pattern::MatchMapping(pat) => {
                    if let Some(rest) = pat.rest() {
                        self.0.push(rest.to_string());
                    }
                }
                _ => {}
            }
        }
    }

    let mut collector = Collector(Vec::new());
    collector.visit_pattern(pattern);
    collector.0
}

#[cfg(test)]
mod tests;
