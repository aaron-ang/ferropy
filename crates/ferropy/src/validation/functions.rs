//! Check function definitions.

use std::{collections::HashSet, mem};

use ruff_python_ast::{Expr, Parameters, Stmt, StmtFunctionDef, visitor::Visitor};
use ruff_text_size::{Ranged, TextRange};

use super::imports::{imported, imports};
use super::{Validator, classes};
use crate::{
    analysis::{
        self,
        classes::{Role, Scope},
        closure, decorators,
        dunder::Dunder,
        unwinding,
    },
    marker,
    syntax::{self, Unsupported},
};

impl<'a> Validator<'a, '_> {
    pub(super) fn unproven(&mut self, parameters: Option<&Parameters>, body: &[Stmt]) {
        for (range, unsupported) in unwinding::unproven(
            self.model,
            self.class_scope(),
            &self.rebound[self.module],
            parameters,
            body,
        ) {
            self.unsupported(range, &unsupported);
        }
    }

    // An overload signature has no native code, so of what runs when Python
    // defines it, only the check that its defaults are bound can have an effect.
    pub(super) fn overload_signature(&mut self, def: &StmtFunctionDef) {
        for decorator in decorators::running(self.program, self.module, def) {
            // In a class body these only choose how Python binds the method.
            let binds = self.class_body
                && ["staticmethod", "classmethod"]
                    .iter()
                    .any(|name| analysis::builtin(self.model, &decorator.expression, name));
            if !binds && !decorators::is_overload(self.model, decorator) {
                let unsupported = Unsupported::new("a decorator on an overload signature", false);
                self.unsupported(decorator.range(), &unsupported);
            }
        }
        for parameter in def.parameters.iter_non_variadic_params() {
            let default = parameter.default.as_deref();
            if let Some(default) = default.filter(|default| !inert_default(default)) {
                let construct = "this default of an overload signature";
                self.unsupported(default.range(), &Unsupported::new(construct, false));
            }
        }
    }

    pub(super) fn function(&mut self, stmt: &'a Stmt, def: &'a StmtFunctionDef, top_level: bool) {
        // The implementation that follows an overload signature is the function.
        if decorators::overload(self.model, def) {
            self.overload_signature(def);
            return;
        }
        let unsupported = if marker::marked(self.program, self.module, def) {
            syntax::function(def)
        } else {
            syntax::statement(stmt)
        };
        if let Some(unsupported) = unsupported {
            self.unsupported(def.name.range(), &unsupported);
        }
        if decorators::decorated(self.program, self.module, def) {
            self.decorated_function(def, top_level);
        }
        if self.in_method {
            self.unsupported(def.name.range(), &Unsupported::new("nested function", true));
        } else if let Some(outer) = self.enclosing.last().map(|(outer, _)| *outer) {
            self.nested(outer, def);
        } else if !self.functions.insert(def.name.as_str()) {
            let construct = format!("redefinition of function `{}`", def.name);
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        } else if self.imported.contains(def.name.as_str()) {
            let construct = format!("function `{}` with the name of an import", def.name);
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        }
        self.signature(def, None);
        self.enclosing.push((def, HashSet::new()));
        self.body(def);
        self.enclosing.pop();
    }

    // Check the decorators that run when a `def` runs.
    fn decorated_function(&mut self, def: &'a StmtFunctionDef, top_level: bool) {
        let running = decorators::running(self.program, self.module, def);
        if !top_level && self.enclosing.is_empty() {
            let unsupported = Unsupported::new("decorator on a function defined in a block", false);
            self.unsupported(running[0].range(), &unsupported);
        }
        for decorator in running {
            if !marker::marker(self.program, self.model, &decorator.expression) {
                self.visit_expr(&decorator.expression);
            }
        }
    }

    // Check a function defined in the scope of `outer`, which the emitter
    // calls directly with the values it reads from the functions around it.
    // It checks the reads of the names `outer` binds, including those of the
    // functions nested in it, which run only after its `def` has.
    fn nested(&mut self, outer: &'a StmtFunctionDef, def: &'a StmtFunctionDef) {
        let redefined = self
            .enclosing
            .last_mut()
            .is_some_and(|(_, names)| !names.insert(def.name.as_str()));
        if redefined {
            let construct = format!("redefinition of function `{}`", def.name);
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        } else if imported(self.model, &outer.body).contains(def.name.as_str()) {
            let construct = format!("function `{}` with the name of an import", def.name);
            self.unsupported(def.name.range(), &Unsupported::new(construct, false));
        }
        for free in closure::free_names(self.model, self.parsed, def) {
            if free.binder != Some(outer.range()) {
                continue;
            }
            let name = &free.name.id;
            let bindings = closure::outer_bindings(outer, &free);
            let unsupported = if free.bindings.iter().any(|&binding| imports(outer, binding)) {
                let construct = format!("closure over `{name}`, which `{}` imports", outer.name);
                Unsupported::new(construct, false)
            } else if closure::fixed(outer, def, &free) {
                continue;
            } else if bindings.is_empty()
                || bindings
                    .iter()
                    .any(|binding| self.function_binding(binding))
            {
                let construct = if closure::deletes(&outer.body, name) {
                    format!("closure over `{name}`, which `{}` deletes", outer.name)
                } else if bindings.len() > 1 {
                    format!("closure over `{name}`, which `{}` rebinds", outer.name)
                } else {
                    format!(
                        "closure over `{name}`, which `{}` binds in a block or after the `def`",
                        outer.name
                    )
                };
                Unsupported::new(construct, false)
            } else {
                // ty types the read with every binding that can reach it.
                continue;
            };
            self.unsupported(free.name.range(), &unsupported);
        }
    }

    fn body(&mut self, def: &'a StmtFunctionDef) {
        let class_body = mem::replace(&mut self.class_body, false);
        self.visit_parameters(&def.parameters);
        self.parameters = ParameterKind::Plain;
        // The clause unbinds its exception before the body may run.
        let clauses = mem::take(&mut self.clauses);
        if let Some(returns) = &def.returns
            && !analysis::never(self.model, returns)
        {
            self.visit_annotation(returns);
        }
        self.visit_body(&def.body);
        if analysis::suspends(def) {
            self.check_resumed(def);
        }
        self.unproven(Some(&def.parameters), &def.body);
        self.class_body = class_body;
        self.clauses = clauses;
    }

    // Check a function defined in a class body. The class check covers how
    // the class binds it and its decorators.
    pub(super) fn method(&mut self, def: &'a StmtFunctionDef, role: Role) {
        if let Some(unsupported) = syntax::function(def) {
            self.unsupported(def.name.range(), &unsupported);
        }
        // Python passes the instance or the class as the first parameter of
        // any method but a static one, and ty infers its type.
        let implicit = def
            .parameters
            .posonlyargs
            .iter()
            .chain(&def.parameters.args)
            .next()
            .filter(|_| role != Role::Static);
        if let Some(default) = implicit.and_then(|param| param.default.as_deref()) {
            let construct = "default value of an instance or class parameter";
            self.unsupported(default.range(), &Unsupported::new(construct, false));
        }
        self.parameters = if def.name.parse::<Dunder>().is_ok_and(Dunder::exits) {
            ParameterKind::Exit
        } else {
            ParameterKind::Plain
        };
        self.signature(def, implicit.map(|param| param.parameter.name.range()));
        if role != Role::Static || def.name.as_str() == "__new__" {
            let mut supers = classes::Supers::new(self.model);
            supers.visit_body(&def.body);
            // `super()` looks a name up from the parameter's current value.
            let changes = implicit.is_some_and(|param| {
                let name = param.name().as_str();
                supers.deleted.contains(name) || analysis::reassigns(self.model, def, name)
            });
            if changes {
                let construct = "`super()` in a method that rebinds or deletes its first parameter";
                for &call in &supers.found {
                    self.unsupported(call, &Unsupported::new(construct, false));
                }
            }
            if supers.deleted.contains("__class__")
                || analysis::declares(self.model, def, "__class__")
            {
                let construct = "`super()` in a method with a variable `__class__`";
                for &call in &supers.found {
                    self.unsupported(call, &Unsupported::new(construct, false));
                }
            }
            self.supers.extend(supers.found);
        }
        if self
            .class
            .is_some_and(|class| matches!(self.classes.entries[class].scope, Scope::Function))
        {
            for free in closure::free_names(self.model, self.parsed, def) {
                if free.binder.is_some()
                    && !self
                        .program
                        .names_class_statically(self.module, &Expr::Name(free.name.clone()))
                {
                    let construct = format!("method of a local class capturing `{}`", free.name.id);
                    self.unsupported(free.name.range(), &Unsupported::new(construct, false));
                }
            }
        }
        let in_method = mem::replace(&mut self.in_method, true);
        self.enclosing.push((def, HashSet::new()));
        self.body(def);
        self.enclosing.pop();
        self.in_method = in_method;
    }

    // An implicit instance or class parameter needs no annotation.
    fn signature(&mut self, def: &'a StmtFunctionDef, implicit: Option<TextRange>) {
        self.check_async(def);
        if def.returns.is_none() {
            self.report.add(
                self.model.file(),
                def.name.range(),
                "missing-annotation",
                format!("unannotated return for `{}`", def.name),
            );
        }
        for param in def.parameters.iter_non_variadic_params() {
            let annotation = param.parameter.annotation.as_deref();
            if implicit == Some(param.parameter.name.range()) {
                continue;
            }
            if annotation.is_none() {
                self.report.add(
                    self.model.file(),
                    param.parameter.name.range(),
                    "missing-annotation",
                    format!("unannotated parameter `{}`", param.parameter.name),
                );
            }
            if annotation.is_none_or(|annotation| self.annotation_error(annotation)) {
                self.tainted.insert(param.parameter.name.range());
            }
        }
        for (param, stars) in [(&def.parameters.vararg, "*"), (&def.parameters.kwarg, "**")] {
            let Some(param) = param else {
                continue;
            };
            if param.annotation.is_none() {
                self.report.add(
                    self.model.file(),
                    param.name.range(),
                    "missing-annotation",
                    format!("unannotated parameter `{stars}{}`", param.name),
                );
                self.tainted.insert(param.name.range());
            } else if self.collection_error(param).is_some() {
                self.tainted.insert(param.name.range());
            }
        }
    }
}

#[derive(PartialEq)]
pub(super) enum ParameterKind {
    Plain,
    // The parameters of an `__exit__` method.
    Exit,
}

// Report whether evaluating a default does nothing but read names.
fn inert_default(default: &Expr) -> bool {
    match default {
        Expr::UnaryOp(unary) => unary.operand.is_number_literal_expr(),
        Expr::Tuple(tuple) => tuple.iter().all(inert_default),
        default => default.is_name_expr() || default.is_literal_expr(),
    }
}
