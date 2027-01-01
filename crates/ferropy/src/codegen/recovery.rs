use std::collections::HashMap;

use proc_macro2::TokenStream;
use quote::quote;

use super::{
    Emitter, Shared, Unsupported,
    comprehensions::Frame,
    operands::{Operand, StmtSite},
};
use crate::analysis::ownership::Operations;
use crate::hir::resolve::{self, recovery as resolve_recovery};
use crate::hir::span::{Span, Spanned};

impl<'db> Emitter<'_, 'db> {
    fn diagnostic<'b>(&'b self, shared: &'b mut Shared) -> Emitter<'b, 'db> {
        Emitter {
            program: self.program,
            module: self.module,
            model: resolve::module_model(self.program, self.module),
            shared,
            classes: self.classes,
            arena: self.arena,
            class: self.class,
            defining: self.defining,
            class_body: self.class_body,
            class_parameter: self.class_parameter.clone(),
            uncalled: self.uncalled.clone(),
            dynamic: self.dynamic.clone(),
            functions: self.functions.clone(),
            nested: self.nested.clone(),
            defined: self.defined.clone(),
            returns: self.returns,
            awaiting: None,
            function: self.function.clone(),
            wide_body: self.wide_body,
            locals: self.locals.clone(),
            ownership: Operations::default(),
            lambda_locals: self.lambda_locals.clone(),
            widened: self.widened.clone(),
            cells: self.cells.clone(),
            generating: self.generating,
            produces: self.produces,
            retry: false,
            bound: self.bound.clone(),
            output: TokenStream::new(),
            loop_depth: self.loop_depth,
            caught: self.caught.clone(),
            tries: self.tries,
            unwind_frames: self.unwind_frames.clone(),
            unwind_loops: self.unwind_loops,
            rebinding: self.rebinding.clone(),
            exits: self.exits.clone(),
            comprehensions: self.comprehensions.clone(),
            shared_targets: self.shared_targets.clone(),
            stored_depth: self.stored_depth,
            rejected: Vec::new(),
            silenced: Vec::new(),
            poisoned: self.poisoned.clone(),
            early: self.early.clone(),
            rebound: self.rebound.clone(),
            declared: self.declared.clone(),
            early_modules: self.early_modules.clone(),
        }
    }

    fn probe_bindings(&mut self, expr: &Operand) {
        // A probe can outlive the lexical frame that bound its names.
        let bound: HashMap<_, _> = self
            .probe_bindings_operand(expr)
            .into_iter()
            .map(|(name, ty)| (name, (quote!(unreachable!()), ty)))
            .collect();
        if !bound.is_empty() {
            self.comprehensions.push(Frame::diagnostic(bound));
        }
    }

    pub(super) fn partial_unit(&self, stmt: StmtSite<'_>) -> bool {
        let resolve = self.resolve();
        let current = resolve_recovery::enclosing_unit(&resolve, stmt.range());
        if !self.poisoned.is_empty()
            || self.shared.gated[self.module]
                .iter()
                .any(|range| resolve_recovery::enclosing_unit(&resolve, *range) == current)
            || self
                .rejected
                .iter()
                .any(|error| resolve_recovery::enclosing_unit(&resolve, error.range) == current)
        {
            return true;
        }
        self.has_partial_types_site(stmt)
    }

    pub(super) fn independent_rejections(&mut self, stmt: StmtSite<'_>) {
        // Each probe owns its transient state: collecting diagnostics cannot
        // widen signatures or change ownership decisions in normal emission.
        let mut checked: Vec<Span> = Vec::new();
        for (expression, condition, poisoned) in self.probe_candidates_site(stmt) {
            if checked
                .iter()
                .any(|range| range.contains_range(expression.range()))
            {
                continue;
            }
            let mut shared = self.shared.clone();
            let mut scope = self.diagnostic(&mut shared);
            scope.probe_bindings(&expression);
            // Emission stopped before it could decide which of these names
            // the code around `expression` binds.
            for name in poisoned {
                scope.poison(&name);
            }
            let result = if condition {
                scope.truth_operand(&expression).map(drop)
            } else {
                scope.value_operand(&expression).map(drop)
            };
            match result {
                Ok(()) => checked.push(expression.range()),
                Err(error) => {
                    if let Ok(rejection) = error.downcast::<Unsupported>()
                        && !self.rejected.iter().any(|known| {
                            known.range == rejection.range
                                && known.code == rejection.code
                                && known.construct.message() == rejection.construct.message()
                        })
                    {
                        self.rejected.push(rejection);
                    }
                }
            }
        }
    }
}
