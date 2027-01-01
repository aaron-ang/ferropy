//! Diagnostic recovery semantic queries isolated from `codegen/`.

use std::collections::HashSet;

use ruff_python_ast::{
    Alias, Comprehension, ElifElseClause, Expr, ExprAttribute, MatchCase, Stmt, UnaryOp,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::types::Type;

use super::{Context, types};
use crate::analysis::{self, aliases::InferredType, named};
use crate::rust_type::{self, RustType};

/// Report whether `node` lacks a complete native type representation for
/// diagnostic recovery.
pub(crate) fn is_incomplete(ctx: &Context<'_, '_>, node: &(impl InferredType + Ranged)) -> bool {
    match node.inferred_type(ctx.model) {
        Some(Type::FunctionLiteral(_) | Type::ModuleLiteral(_) | Type::ClassLiteral(_)) => false,
        _ => ctx.ty(node).is_err(),
    }
}

/// Collect comprehension and lambda parameter bindings from enclosing lexical
/// frames that `expr` references, for diagnostic probing.
pub(crate) fn probe_bindings(ctx: &Context<'_, '_>, expr: &Expr) -> Vec<(String, RustType)> {
    struct Collector<'a, 'b, 'db> {
        ctx: &'a Context<'b, 'db>,
        range: TextRange,
        bound: Vec<(String, RustType)>,
    }

    impl<'a> Visitor<'a> for Collector<'_, '_, '_> {
        fn visit_expr(&mut self, expr: &'a Expr) {
            if let Expr::Name(name) = expr
                && name.ctx.is_load()
                && let Some(reaching) = self.ctx.model.reaching_definitions(name)
                && reaching.identifies_all_bindings()
                && !reaching.definitions().is_empty()
                && reaching.definitions().iter().all(|definition| {
                    let db = self.ctx.model.db();
                    definition.file(db) == self.ctx.model.file()
                        && matches!(
                            definition.kind(db),
                            DefinitionKind::Comprehension(_) | DefinitionKind::LambdaParameter(_)
                        )
                        && !self.range.contains_range(
                            definition
                                .focus_range(db, &self.ctx.program.modules[self.ctx.module].parsed)
                                .range(),
                        )
                })
                && let Ok(ty) = self.ctx.ty(name)
            {
                self.bound.push((name.id.to_string(), ty));
            }
            visitor::walk_expr(self, expr);
        }
    }

    let mut collector = Collector {
        ctx,
        range: expr.range(),
        bound: Vec::new(),
    };
    collector.visit_expr(expr);
    collector.bound
}

/// The range of the top-level function definition containing `range`, if any.
pub(crate) fn enclosing_unit(ctx: &Context<'_, '_>, range: TextRange) -> Option<TextRange> {
    ctx.program.modules[ctx.module]
        .parsed
        .suite()
        .iter()
        .find_map(|stmt| {
            if let Stmt::FunctionDef(def) = stmt
                && def.range().contains_range(range)
            {
                return Some(def.range());
            }
            None
        })
}

/// Report whether `stmt` references any incomplete type, gated definition, or
/// rejected class member.
pub(crate) fn has_partial_types(
    ctx: &Context<'_, '_>,
    gated: &[Vec<TextRange>],
    undeclared: &[(usize, TextRange)],
    stmt: &Stmt,
) -> bool {
    struct PartialTypes<'a, 'b, 'db> {
        ctx: &'a Context<'b, 'db>,
        gated: &'a [Vec<TextRange>],
        undeclared: &'a [(usize, TextRange)],
        partial: bool,
    }

    impl PartialTypes<'_, '_, '_> {
        fn is_gated(&self, module: usize, defined: TextRange) -> bool {
            self.gated[module]
                .iter()
                .any(|range| range.intersect(defined).is_some())
                || self
                    .undeclared
                    .iter()
                    .any(|&(owner, name)| owner == module && defined.contains_range(name))
        }

        fn rejected_member(&self, attr: &ExprAttribute) -> bool {
            let Some(ty) = attr.value.inferred_type(self.ctx.model) else {
                return false;
            };
            let classes = self.ctx.classes;
            let name = classes.mangled(self.ctx.class, &attr.attr);
            classes
                .of_type(self.ctx.model, ty, self.ctx.class)
                .into_iter()
                .flat_map(|(class, _)| self.ctx.program.classes.family(class))
                .filter_map(|class| classes.member(class, &name))
                .any(|(owner, members)| {
                    let module = classes.entries[owner].module;
                    members
                        .iter()
                        .any(|member| self.is_gated(module, member.range))
                })
        }
    }

    impl<'a> Visitor<'a> for PartialTypes<'_, '_, '_> {
        fn visit_alias(&mut self, alias: &'a Alias) {
            self.partial |= is_incomplete(self.ctx, alias);
        }

        fn visit_expr(&mut self, expr: &'a Expr) {
            if !analysis::unreachable(self.ctx.model, expr.range()) {
                self.partial |= is_incomplete(self.ctx, expr);
                self.partial |= self
                    .ctx
                    .program
                    .statements(self.ctx.module, expr)
                    .into_iter()
                    .any(|(module, defined)| self.is_gated(module, defined));
                if let Expr::Attribute(attr) = expr {
                    self.partial |= self.rejected_member(attr);
                }
                visitor::walk_expr(self, expr);
            }
        }
    }

    let mut types = PartialTypes {
        ctx,
        gated,
        undeclared,
        partial: false,
    };
    types.visit_stmt(stmt);
    types.partial
}

/// One candidate sub-expression inside a failed statement to probe independently.
pub(crate) struct ProbeCandidate<'a> {
    pub(crate) expr: &'a Expr,
    pub(crate) condition: bool,
    pub(crate) poisoned: Vec<String>,
}

/// Collect the independent probe candidates inside `stmt` that are not already
/// gated, unreachable, or untyped.
pub(crate) fn probe_candidates<'a>(
    ctx: &Context<'_, '_>,
    gated: &[TextRange],
    stmt: &'a Stmt,
) -> Vec<ProbeCandidate<'a>> {
    struct Expressions<'a, 'b> {
        found: Vec<(&'a Expr, bool)>,
        called: HashSet<TextRange>,
        gated: &'b [TextRange],
    }

    impl<'a> Expressions<'a, '_> {
        fn statement(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::If(stmt) => {
                    self.condition(&stmt.test);
                    for clause in &stmt.elif_else_clauses {
                        self.visit_elif_else_clause(clause);
                    }
                }
                Stmt::While(stmt) => self.condition(&stmt.test),
                Stmt::Assert(stmt) => {
                    self.condition(&stmt.test);
                    if let Some(message) = &stmt.msg {
                        self.visit_expr(message);
                    }
                }
                _ => visitor::walk_stmt(self, stmt),
            }
        }

        fn condition(&mut self, expr: &'a Expr) {
            self.found.push((expr, true));
            if let Expr::BoolOp(boolean) = expr {
                for value in &boolean.values {
                    self.condition(value);
                }
            } else {
                self.nested(expr);
            }
        }

        fn nested(&mut self, expr: &'a Expr) {
            match expr {
                Expr::UnaryOp(unary) if unary.op == UnaryOp::Not => {
                    self.condition(&unary.operand);
                }
                Expr::If(choice) => {
                    self.condition(&choice.test);
                    self.visit_expr(&choice.body);
                    self.visit_expr(&choice.orelse);
                }
                Expr::Call(call) => {
                    self.called.insert(call.func.range());
                    visitor::walk_expr(self, expr);
                }
                _ => visitor::walk_expr(self, expr),
            }
        }
    }

    impl<'a> Visitor<'a> for Expressions<'a, '_> {
        fn visit_stmt(&mut self, _: &'a Stmt) {}

        fn visit_annotation(&mut self, _: &'a Expr) {}

        fn visit_elif_else_clause(&mut self, clause: &'a ElifElseClause) {
            if let Some(test) = &clause.test {
                self.condition(test);
            }
        }

        fn visit_match_case(&mut self, case: &'a MatchCase) {
            self.visit_pattern(&case.pattern);
            if let Some(guard) = &case.guard {
                self.condition(guard);
            }
        }

        fn visit_comprehension(&mut self, comprehension: &'a Comprehension) {
            self.visit_expr(&comprehension.iter);
            self.visit_expr(&comprehension.target);
            for condition in &comprehension.ifs {
                self.condition(condition);
            }
        }

        fn visit_expr(&mut self, expr: &'a Expr) {
            if let Expr::Lambda(lambda) = expr
                && let Some(parameters) = &lambda.parameters
                && self
                    .gated
                    .iter()
                    .any(|range| range.intersect(parameters.range()).is_some())
            {
                return;
            }
            self.found.push((expr, false));
            self.nested(expr);
        }
    }

    let mut expressions = Expressions {
        found: Vec::new(),
        called: HashSet::new(),
        gated,
    };
    expressions.statement(stmt);

    let is_builtin_method = |expr: &Expr| {
        let Some(attr) = expr.as_attribute_expr() else {
            return false;
        };
        let Ok(receiver) = ctx.ty(attr.value.as_ref()) else {
            return false;
        };
        rust_type::builtin_method(ctx.model, receiver, attr)
    };

    let mut candidates = Vec::new();
    let Expressions { found, called, .. } = expressions;
    for (expression, condition) in found {
        if expression.is_name_expr()
            || called.contains(&expression.range()) && is_builtin_method(expression)
            || types::is_function_literal(ctx, expression)
            || matches!((stmt, expression), (Stmt::Expr(statement), Expr::Call(call))
                if statement.value.range() == expression.range()
                    && analysis::builtin(ctx.model, &call.func, "print"))
            || analysis::unreachable(ctx.model, expression.range())
            || ctx.ty(expression).is_err()
            || gated
                .iter()
                .any(|range| range.intersect(expression.range()).is_some())
        {
            continue;
        }
        let mut poisoned = Vec::new();
        for name in named::header_targets(stmt) {
            if !expression.range().contains_range(name.range()) {
                poisoned.push(name.id.to_string());
            }
        }
        if let Stmt::Match(stmt) = stmt {
            for case in &stmt.cases {
                for name in named::captures(&case.pattern) {
                    poisoned.push(name.to_string());
                }
            }
        }
        candidates.push(ProbeCandidate {
            expr: expression,
            condition,
            poisoned,
        });
    }
    candidates
}
