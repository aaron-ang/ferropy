use std::collections::{HashMap, HashSet};

use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{
    Alias, Comprehension, ElifElseClause, Expr, ExprAttribute, MatchCase, Stmt, UnaryOp,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::definition::DefinitionKind;
use ty_python_semantic::{SemanticModel, types::Type};

use super::{Emitter, Shared, Unsupported, comprehensions::Frame, expr::Typed};
use crate::analysis::{self, aliases::InferredType, named, ownership::Operations};

struct PartialTypes<'a, 'b, 'db> {
    scope: &'a Emitter<'b, 'db>,
    partial: bool,
}

impl PartialTypes<'_, '_, '_> {
    fn incomplete(&self, node: &(impl InferredType + Ranged)) -> bool {
        match node.inferred_type(&self.scope.model) {
            Some(Type::FunctionLiteral(_) | Type::ModuleLiteral(_) | Type::ClassLiteral(_)) => {
                false
            }
            _ => self.scope.ty(node).is_err(),
        }
    }

    fn gated(&self, module: usize, defined: TextRange) -> bool {
        self.scope.shared.gated[module]
            .iter()
            .any(|range| range.intersect(defined).is_some())
    }

    // Report whether `attr` can name a member of a class, or of one of its
    // subclasses, whose definition was rejected.
    fn rejected_member(&self, attr: &ExprAttribute) -> bool {
        let Some(ty) = attr.value.inferred_type(&self.scope.model) else {
            return false;
        };
        let classes = self.scope.classes;
        let name = classes.mangled(self.scope.class, &attr.attr);
        classes
            .of_type(&self.scope.model, ty, self.scope.class)
            .into_iter()
            .flat_map(|(class, _)| self.scope.program.classes.family(class))
            .filter_map(|class| classes.member(class, &name))
            .any(|(owner, members)| {
                let module = classes.entries[owner].module;
                members
                    .iter()
                    .any(|member| self.gated(module, member.range))
            })
    }
}

impl<'a> Visitor<'a> for PartialTypes<'_, '_, '_> {
    fn visit_alias(&mut self, alias: &'a Alias) {
        self.partial |= self.incomplete(alias);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if !analysis::unreachable(&self.scope.model, expr.range()) {
            self.partial |= self.incomplete(expr);
            if let Expr::Name(name) = expr
                && let Some(reaching) = self.scope.model.reaching_definitions(name)
            {
                self.partial |= reaching.definitions().iter().any(|definition| {
                    let db = self.scope.model.db();
                    self.scope
                        .program
                        .module_index(definition.file(db))
                        .is_some_and(|module| {
                            let defined = definition
                                .full_range(db, &self.scope.program.modules[module].parsed)
                                .range();
                            self.gated(module, defined)
                        })
                });
            }
            if let Expr::Attribute(attr) = expr {
                self.partial |= self.rejected_member(attr);
            }
            visitor::walk_expr(self, expr);
        }
    }
}

// The expressions of a statement that are emitted one by one.
struct Expressions<'a, 'b> {
    // Each expression, and whether the code only tests its truth.
    found: Vec<(&'a Expr, bool)>,
    // What the calls among them call.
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
        // The body of a lambda reads the parameters that the gate
        // reported.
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

struct ProbeBindings<'a, 'b, 'db> {
    scope: &'a Emitter<'b, 'db>,
    range: TextRange,
    bound: HashMap<String, Typed>,
}

impl<'a> Visitor<'a> for ProbeBindings<'_, '_, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr
            && name.ctx.is_load()
            && let Some(reaching) = self.scope.model.reaching_definitions(name)
            && reaching.identifies_all_bindings()
            && !reaching.definitions().is_empty()
            && reaching.definitions().iter().all(|definition| {
                let db = self.scope.model.db();
                definition.file(db) == self.scope.model.file()
                    && matches!(
                        definition.kind(db),
                        DefinitionKind::Comprehension(_) | DefinitionKind::LambdaParameter(_)
                    )
                    && !self.range.contains_range(
                        definition
                            .focus_range(db, &self.scope.program.modules[self.scope.module].parsed)
                            .range(),
                    )
            })
            && let Ok(ty) = self.scope.ty(name)
        {
            self.bound
                .insert(name.id.to_string(), (quote!(unreachable!()), ty));
        }
        visitor::walk_expr(self, expr);
    }
}

impl<'db> Emitter<'_, 'db> {
    fn diagnostic<'b>(&'b self, shared: &'b mut Shared) -> Emitter<'b, 'db> {
        Emitter {
            program: self.program,
            module: self.module,
            model: SemanticModel::new(self.model.db(), self.model.program_file()),
            shared,
            classes: self.classes,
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
            lambda_parameters: self.lambda_parameters.clone(),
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

    fn probe_bindings(&mut self, expr: &Expr) {
        // A probe can outlive the lexical frame that bound its names.
        let mut bindings = ProbeBindings {
            scope: self,
            range: expr.range(),
            bound: HashMap::new(),
        };
        bindings.visit_expr(expr);
        let bound = bindings.bound;
        if !bound.is_empty() {
            self.comprehensions.push(Frame::diagnostic(bound));
        }
    }

    pub(super) fn partial_unit(&self, stmt: &Stmt) -> bool {
        let unit = |range: TextRange| {
            self.program.modules[self.module]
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
        };
        let current = unit(stmt.range());
        if !self.poisoned.is_empty()
            || self.shared.gated[self.module]
                .iter()
                .any(|range| unit(*range) == current)
            || self
                .rejected
                .iter()
                .any(|error| unit(error.range) == current)
        {
            return true;
        }
        let mut types = PartialTypes {
            scope: self,
            partial: false,
        };
        types.visit_stmt(stmt);
        types.partial
    }

    pub(super) fn independent_rejections(&mut self, stmt: &Stmt) {
        let mut expressions = Expressions {
            found: Vec::new(),
            called: HashSet::new(),
            gated: &self.shared.gated[self.module],
        };
        expressions.statement(stmt);
        // Each probe owns its transient state: collecting diagnostics cannot
        // widen signatures or change ownership decisions in normal emission.
        let mut checked: Vec<TextRange> = Vec::new();
        let Expressions { found, called, .. } = expressions;
        for (expression, condition) in found {
            if checked
                .iter()
                .any(|range| range.contains_range(expression.range()))
                || expression.is_name_expr()
                // The call that calls a method of a built-in type reports it.
                || called.contains(&expression.range())
                    && self.builtin_method_read(expression).is_some()
                || matches!(
                    expression.inferred_type(&self.model),
                    Some(Type::FunctionLiteral(_))
                )
                || matches!((stmt, expression), (Stmt::Expr(statement), Expr::Call(call))
                    if statement.value.range() == expression.range()
                        && analysis::builtin(&self.model, &call.func, "print"))
                || analysis::unreachable(&self.model, expression.range())
                || self.ty(expression).is_err()
                || self.shared.gated[self.module]
                    .iter()
                    .any(|range| range.intersect(expression.range()).is_some())
            {
                continue;
            }
            let mut shared = self.shared.clone();
            let mut scope = self.diagnostic(&mut shared);
            scope.probe_bindings(expression);
            // Emission stopped before it could decide which of these names
            // the code around `expression` binds.
            for name in named::header_targets(stmt) {
                if !expression.range().contains_range(name.range()) {
                    scope.poison(&name.id);
                }
            }
            if let Stmt::Match(stmt) = stmt {
                for case in &stmt.cases {
                    for name in named::captures(&case.pattern) {
                        scope.poison(name);
                    }
                }
            }
            let result = if condition {
                scope.truth(expression).map(drop)
            } else {
                scope.expr(expression).map(drop)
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
