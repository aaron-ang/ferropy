//! Find the code in each unit that depends on another unit.

use std::collections::{HashMap, HashSet};

use ruff_python_ast::{
    Comprehension, ExceptHandler, Expr, ExprCall, ExprContext, ExprName, Pattern, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange, TextSize};
use ty_python_semantic::{HasType, ProgramEnvironment, types::Type};

use super::{
    Kind, Reference, Unit,
    bindings::{self, Owners},
};
use crate::program::{self, Program};

/// Fill in each unit's references: the program functions ty resolves its
/// calls and uses to, and the units that bind the globals it reads or
/// writes.
pub(super) fn collect(
    program: &Program,
    units: &mut [Unit],
    functions: &HashMap<(usize, TextSize), usize>,
    owners: &Owners,
) {
    let names: Vec<_> = units
        .iter()
        .map(|unit| unit.function.map(|def| def.name.to_string()))
        .collect();
    for (index, unit) in units.iter_mut().enumerate() {
        let module = &program.modules[unit.module];
        let model = &module.model;
        let mut collector = Collector {
            program,
            module: unit.module,
            environment: model.program_environment(),
            functions,
            owners,
            names: &names,
            declared: None,
            comprehension: false,
            references: Vec::new(),
        };
        match unit.function {
            Some(def) => {
                collector.declared = Some(scope(&def.body));
                for decorator in &def.decorator_list {
                    collector.visit_decorator(decorator);
                }
                collector.visit_parameters(&def.parameters);
                if let Some(returns) = &def.returns {
                    collector.visit_annotation(returns);
                }
                collector.visit_body(&def.body);
            }
            None => module
                .parsed
                .suite()
                .iter()
                .filter(|stmt| !matches!(stmt, Stmt::FunctionDef(_)))
                .for_each(|stmt| collector.visit_stmt(stmt)),
        }
        unit.references = collector.references;
        unit.references
            .retain(|reference| reference.target != index);
    }
}

struct Collector<'p, 'db> {
    program: &'p Program<'db>,
    module: usize,
    environment: ProgramEnvironment<'db>,
    functions: &'p HashMap<(usize, TextSize), usize>,
    owners: &'p Owners,
    /// Each unit's function name.
    names: &'p [Option<String>],
    /// The globals the enclosing function or class body declares, or `None`
    /// at the top level, where every name is global.
    declared: Option<HashSet<String>>,
    /// Whether the visitor is in a comprehension's target, whose names bind
    /// in the comprehension's own scope.
    comprehension: bool,
    references: Vec<Reference>,
}

impl Collector<'_, '_> {
    // Reference what a name or attribute load resolves to.
    fn load(&mut self, expr: &Expr, call: bool) {
        let kind = |function: bool| match (call, function) {
            (true, _) => Kind::Call,
            (false, true) => Kind::Use,
            (false, false) => Kind::Read,
        };
        let spelling = self.spelling(expr);
        if let Some(target) = self.function(expr) {
            self.push(target, kind(true), spelling.clone(), expr.range(), None);
        }
        let (module, name) = match expr {
            Expr::Name(name) if self.global(name) => (self.module, name.id.as_str()),
            Expr::Attribute(attribute) => {
                let Some(module) = self.program.module_of(self.module, &attribute.value) else {
                    return;
                };
                (module, attribute.attr.as_str())
            }
            _ => return,
        };
        for (target, star) in self.owners.get(module, name) {
            let function = self.names[target].as_deref() == Some(name);
            let star = star.map(str::to_owned);
            self.push(target, kind(function), spelling.clone(), expr.range(), star);
        }
    }

    // Reference the other units that bind a global this unit binds.
    fn write(&mut self, name: &str, range: TextRange) {
        if self
            .declared
            .as_ref()
            .is_some_and(|declared| !declared.contains(name))
        {
            return;
        }
        for (target, star) in self.owners.get(self.module, name) {
            let star = star.map(str::to_owned);
            self.push(target, Kind::Write, name.to_owned(), range, star);
        }
    }

    // Reference the units that bind the module attribute a `setattr` or
    // `delattr` call binds, or every global of the module when the call
    // computes the name.
    fn setattr(&mut self, call: &ExprCall) {
        let Some((module, name)) = bindings::setattr(self.program, self.module, call) else {
            return;
        };
        let owners = match name {
            Some(name) => self
                .owners
                .get(module, name)
                .into_iter()
                .map(|(target, star)| (Some(name.to_owned()), target, star))
                .collect(),
            None => self.owners.module(module),
        };
        let object = self.spelling(&call.arguments.args[0]);
        for (name, target, star) in owners {
            let spelling = match name {
                Some(name) => format!("{object}.{name}"),
                None => bindings::spelling(self.program, self.module, call),
            };
            let star = star.map(str::to_owned);
            self.push(target, Kind::Write, spelling, call.range(), star);
        }
    }

    // How the code spells a name or attribute, on one line even when the
    // source splits it.
    fn spelling(&self, expr: &Expr) -> String {
        match expr {
            Expr::Name(name) => name.id.to_string(),
            Expr::Attribute(attribute) => {
                format!("{}.{}", self.spelling(&attribute.value), attribute.attr)
            }
            _ => bindings::spelling(self.program, self.module, expr),
        }
    }

    // The program function ty resolves `expr` to.
    fn function(&self, expr: &Expr) -> Option<usize> {
        let model = &self.program.modules[self.module].model;
        let db = model.db();
        let ty @ Type::FunctionLiteral(_) = expr.inferred_type(model)? else {
            return None;
        };
        let definition = ty.definition(db, &self.environment)?.definition()?;
        let module = self.program.module_index(definition.file(db))?;
        let parsed = &self.program.modules[module].parsed;
        let start = definition.focus_range(db, parsed).range().start();
        self.functions.get(&(module, start)).copied()
    }

    // Whether a name load may read a module global. Names ty cannot resolve
    // count as globals.
    fn global(&self, name: &ExprName) -> bool {
        let model = &self.program.modules[self.module].model;
        let db: &dyn ty_python_core::Db = model.db();
        model.reaching_definitions(name).is_none_or(|resolution| {
            let definitions = resolution.definitions();
            definitions.is_empty()
                || definitions
                    .iter()
                    .any(|definition| definition.file_scope(db).is_global())
        })
    }

    // Visit a function or class body, whose names are local unless it
    // declares them global.
    fn visit_scope(&mut self, body: &[Stmt]) {
        let outer = self.declared.replace(scope(body));
        self.visit_body(body);
        self.declared = outer;
    }

    fn push(
        &mut self,
        target: usize,
        kind: Kind,
        name: String,
        range: TextRange,
        star: Option<String>,
    ) {
        self.references.push(Reference {
            target,
            kind,
            name,
            range,
            star,
        });
    }
}

fn scope(body: &[Stmt]) -> HashSet<String> {
    bindings::declared(body)
        .into_iter()
        .map(str::to_owned)
        .collect()
}

impl<'a> Visitor<'a> for Collector<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(def) => {
                self.write(&def.name, def.name.range());
                for decorator in &def.decorator_list {
                    self.visit_decorator(decorator);
                }
                self.visit_parameters(&def.parameters);
                if let Some(returns) = &def.returns {
                    self.visit_annotation(returns);
                }
                self.visit_scope(&def.body);
                return;
            }
            Stmt::ClassDef(class) => {
                self.write(&class.name, class.name.range());
                for decorator in &class.decorator_list {
                    self.visit_decorator(decorator);
                }
                if let Some(arguments) = &class.arguments {
                    self.visit_arguments(arguments);
                }
                self.visit_scope(&class.body);
                return;
            }
            Stmt::Import(import) => {
                for alias in &import.names {
                    self.write(program::bound_name(alias, false), alias.range());
                }
            }
            Stmt::ImportFrom(import) => {
                let source = self.program.source_index(self.module, import);
                // Reads of the names a `*` import binds reference their owners.
                let aliases = import
                    .names
                    .iter()
                    .filter(|alias| alias.name.as_str() != "*");
                for alias in aliases {
                    let name = program::bound_name(alias, true);
                    if let Some(source) = source {
                        for (target, star) in self.owners.get(source, &alias.name) {
                            let kind = if self.names[target].as_deref() == Some(alias.name.as_str())
                            {
                                Kind::Use
                            } else {
                                Kind::Read
                            };
                            let star = star.map(str::to_owned);
                            self.push(target, kind, name.to_owned(), alias.range(), star);
                        }
                    }
                    self.write(name, alias.range());
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Call(call) => {
                self.setattr(call);
                self.load(&call.func, true);
                match &*call.func {
                    Expr::Name(_) => {}
                    Expr::Attribute(attribute) => self.visit_expr(&attribute.value),
                    func => self.visit_expr(func),
                }
                self.visit_arguments(&call.arguments);
            }
            Expr::Name(name) if name.ctx == ExprContext::Load => self.load(expr, false),
            Expr::Name(_) if self.comprehension => {}
            Expr::Name(name) => self.write(&name.id, name.range),
            Expr::Attribute(attribute) if bindings::binds(attribute.ctx) => {
                if let Some(module) = self.program.module_of(self.module, &attribute.value) {
                    let spelling = self.spelling(expr);
                    for (target, star) in self.owners.get(module, &attribute.attr) {
                        let star = star.map(str::to_owned);
                        self.push(target, Kind::Write, spelling.clone(), expr.range(), star);
                    }
                }
                self.visit_expr(&attribute.value);
            }
            Expr::Attribute(attribute) => {
                self.load(expr, false);
                self.visit_expr(&attribute.value);
            }
            _ => visitor::walk_expr(self, expr),
        }
    }

    fn visit_comprehension(&mut self, comprehension: &'a Comprehension) {
        self.visit_expr(&comprehension.iter);
        self.comprehension = true;
        self.visit_expr(&comprehension.target);
        self.comprehension = false;
        for condition in &comprehension.ifs {
            self.visit_expr(condition);
        }
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(inner) = handler;
        if let Some(name) = &inner.name {
            self.write(name, name.range());
        }
        visitor::walk_except_handler(self, handler);
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        let name = match pattern {
            Pattern::MatchAs(pattern) => pattern.name.as_ref(),
            Pattern::MatchStar(pattern) => pattern.name.as_ref(),
            Pattern::MatchMapping(pattern) => pattern.rest.as_ref(),
            _ => None,
        };
        if let Some(name) = name {
            self.write(name, name.range());
        }
        visitor::walk_pattern(self, pattern);
    }
}
