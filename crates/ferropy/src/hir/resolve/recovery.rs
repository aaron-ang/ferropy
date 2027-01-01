//! Diagnostic recovery semantic queries isolated from `codegen/`.

use ruff_python_ast::{
    Expr,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::types::Type;

use super::Context;
use crate::analysis::aliases::InferredType;
use crate::rust_type::RustType;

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
