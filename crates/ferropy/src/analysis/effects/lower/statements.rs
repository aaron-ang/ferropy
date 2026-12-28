use std::collections::HashMap;

use ruff_python_ast::{
    Expr, PythonVersion, Stmt, StmtClassDef, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged;
use ty_python_semantic::HasDefinition as _;

use super::super::{Cause, Effect, Invocation, Phase, Values, graph::Body};
use super::{Collector, plain, unknown};
use crate::analysis;
use crate::analysis::decorators;

impl<'a> Collector<'_, 'a, '_> {
    fn annotations(&self) -> bool {
        if self.version() >= PythonVersion::PY314 {
            return false;
        }
        !self.engine.program.modules[self.module()].parsed.suite().iter().any(|stmt| {
            matches!(stmt, Stmt::ImportFrom(import) if import.module.as_deref() == Some("__future__") && import.names.iter().any(|alias| alias.name.as_str() == "annotations"))
        })
    }

    fn definition(&mut self, def: &'a StmtFunctionDef) {
        let module = self.module();
        let model = &self.engine.program.modules[module].model;
        if decorators::overload(model, def) {
            return;
        }
        let definition = def.definition(model);
        let Some(&function) = self.engine.definitions.get(&definition) else {
            self.uncertain(def, Cause::Unsupported);
            return;
        };
        let decorators: Vec<_> = def
            .decorator_list
            .iter()
            .map(|decorator| self.expr(&decorator.expression))
            .collect();
        for parameter in def.parameters.iter_non_variadic_params() {
            if let Some(default) = &parameter.default {
                let values = self.expr(default);
                self.default(function, &parameter.parameter, &values);
                self.lifetime(default.as_ref(), &values);
            }
        }
        if self.annotations() {
            for parameter in &def.parameters {
                if let Some(annotation) = parameter.annotation() {
                    self.expr(annotation);
                }
            }
        }
        if self.annotations()
            && let Some(annotation) = &def.returns
        {
            self.expr(annotation);
        }
        let mut value = Values::from([self.engine.function_value(self.node, function)]);
        for decorator in decorators.iter().rev() {
            value = self.activate(
                decorator,
                Phase::Immediate,
                Invocation::Direct,
                def,
                &[value],
                &HashMap::new(),
            );
        }
        if !def.decorator_list.is_empty() {
            self.engine.bind(self.node, definition, &value);
        }
        if !matches!(self.engine.bodies[self.node].2, Body::Module) {
            self.uncertain(def, Cause::Lifetime);
        }
    }
    fn class(&mut self, class: &'a StmtClassDef) {
        self.uncertain(class, Cause::Protocol);
        self.uncertain(class, Cause::Attribute);
        self.uncertain(class, Cause::Lifetime);
        let decorators: Vec<_> = class
            .decorator_list
            .iter()
            .map(|decorator| self.expr(&decorator.expression))
            .collect();
        if let Some(arguments) = &class.arguments {
            self.visit_arguments(arguments);
        }
        self.class_depth += 1;
        self.visit_body(&class.body);
        self.class_depth -= 1;
        for decorator in decorators.iter().rev() {
            self.activate(
                decorator,
                Phase::Immediate,
                Invocation::Direct,
                class,
                &[unknown()],
                &HashMap::new(),
            );
        }
    }
}

impl<'a> Visitor<'a> for Collector<'_, 'a, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        self.expr(expr);
    }
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        if analysis::unreachable(
            &self.engine.program.modules[self.module()].model,
            stmt.range(),
        ) {
            return;
        }
        match stmt {
            Stmt::FunctionDef(def) => self.definition(def),
            Stmt::Pass(_) => {}
            Stmt::TypeAlias(_) => {
                self.uncertain(stmt, Cause::Lifetime);
            }
            Stmt::Expr(value) => {
                let result = self.expr(&value.value);
                self.lifetime(stmt, &result);
            }
            Stmt::Assign(assign) => {
                let values = self.expr(&assign.value);
                for target in &assign.targets {
                    self.target(target, &values);
                }
            }
            Stmt::AnnAssign(assign) => {
                if self.annotations()
                    && (matches!(self.engine.bodies[self.node].2, Body::Module)
                        || self.class_depth > 0)
                {
                    self.expr(&assign.annotation);
                }
                if let Some(value) = &assign.value {
                    let values = self.expr(value);
                    self.target(&assign.target, &values);
                }
            }
            Stmt::Return(value) => {
                let values = value
                    .value
                    .as_ref()
                    .map_or_else(plain, |value| self.expr(value));
                self.engine.result(self.node, &values);
            }
            Stmt::For(loop_) => {
                let values = self.expr(&loop_.iter);
                let yielded = self.activate(
                    &values,
                    Phase::Iterated,
                    Invocation::Direct,
                    loop_.iter.as_ref(),
                    &[],
                    &HashMap::new(),
                );
                self.uncertain(stmt, Cause::Protocol);
                if loop_.is_async {
                    self.record(stmt, Effect::Suspend, Cause::Primitive("async for"));
                }
                self.target(&loop_.target, &yielded);
                self.visit_body(&loop_.body);
                self.visit_body(&loop_.orelse);
            }
            Stmt::If(_) | Stmt::While(_) => {
                self.uncertain(stmt, Cause::Protocol);
                visitor::walk_stmt(self, stmt);
            }
            Stmt::ClassDef(class) => self.class(class),
            Stmt::Import(import) => {
                self.uncertain(stmt, Cause::Import);
                for alias in &import.names {
                    for module in self.engine.program.import_alias(self.module(), alias) {
                        self.engine
                            .edge(self.node, module, Phase::Immediate, Invocation::Direct);
                    }
                }
            }
            Stmt::ImportFrom(import) => {
                self.uncertain(stmt, Cause::Import);
                for module in self.engine.program.import_from(self.module(), import) {
                    self.engine
                        .edge(self.node, module, Phase::Immediate, Invocation::Direct);
                }
            }
            _ => {
                self.uncertain(stmt, Cause::Unsupported);
                self.uncertain(stmt, Cause::Lifetime);
                visitor::walk_stmt(self, stmt);
            }
        }
    }
}
