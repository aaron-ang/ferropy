//! Find the units that bind each module global.

use std::collections::HashMap;

use ruff_db::source;
use ruff_python_ast::{
    Alias, Comprehension, ExceptHandler, Expr, ExprAttribute, ExprCall, ExprContext, Identifier,
    Pattern, Stmt, StmtImportFrom,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextSize};
use ty_python_semantic::{HasType, types::Type};

use super::exports::Exports;
use crate::program::{self, Program};

/// A unit that may bind a name, with the code through which it may, such as
/// a `*` import from outside the program, if it is not known to.
type Owner = (usize, Option<String>);

/// The units that may bind each global, by module and name.
#[derive(Default)]
pub(super) struct Owners {
    units: HashMap<(usize, String), Vec<Owner>>,
    /// For each module, the units that may bind any of its names, with the
    /// code as written: top levels through `*` imports from outside the
    /// program, and units through `setattr` or `delattr` with a computed
    /// name.
    stars: HashMap<usize, Vec<(usize, String)>>,
}

impl Owners {
    /// The units that may bind `name` in `module`, each with the code
    /// through which it may, if it is not known to.
    pub(super) fn get(&self, module: usize, name: &str) -> Vec<(usize, Option<&str>)> {
        let known = self.units.get(&(module, name.to_owned()));
        let mut units: Vec<_> = known
            .into_iter()
            .flatten()
            .map(|(unit, star)| (*unit, star.as_deref()))
            .collect();
        for (top, import) in self.stars.get(&module).into_iter().flatten() {
            if !units.iter().any(|&(unit, _)| unit == *top) {
                units.push((*top, Some(import.as_str())));
            }
        }
        // Units in program order, so reports do not depend on hashing.
        units.sort_unstable();
        units
    }

    /// Every unit that may bind a global of `module`, with the name, or
    /// `None` and the code through which it may bind any name.
    pub(super) fn module(&self, module: usize) -> Vec<(Option<String>, usize, Option<&str>)> {
        let known = self.units.iter().filter(|((owner, _), _)| *owner == module);
        let mut units: Vec<_> = known
            .flat_map(|((_, name), units)| {
                units
                    .iter()
                    .map(|(unit, star)| (Some(name.clone()), *unit, star.as_deref()))
            })
            .collect();
        for (unit, code) in self.stars.get(&module).into_iter().flatten() {
            units.push((None, *unit, Some(code.as_str())));
        }
        // Program order, so reports do not depend on hashing.
        units.sort_unstable();
        units
    }

    fn add_star(&mut self, module: usize, star: (usize, String)) -> bool {
        let stars = self.stars.entry(module).or_default();
        let new = !stars.contains(&star);
        if new {
            stars.push(star);
        }
        new
    }

    // A unit known to bind the name replaces the same unit through a `*`
    // import.
    fn add(&mut self, module: usize, name: &str, unit: usize, star: Option<&str>) -> bool {
        let units = self.units.entry((module, name.to_owned())).or_default();
        match units.iter_mut().find(|(owner, _)| *owner == unit) {
            Some((_, found)) if found.is_some() && star.is_none() => {
                *found = None;
                true
            }
            Some(_) => false,
            None => {
                units.push((unit, star.map(str::to_owned)));
                true
            }
        }
    }
}

/// A function binds its name, the globals its body declares and stores or
/// deletes, and the names its decorators, defaults and annotations store.
/// The top level binds every other name its statements store or delete
/// outside function, class and comprehension scopes, and the globals those
/// scopes declare and bind. A unit that stores or deletes `m.X`, or calls
/// `setattr` or `delattr` on `m`, for a program module `m`, binds `X` in
/// `m`, or any name when the call computes it. `from m import X` also takes
/// the owners of `X` in `m`, and `from m import *` those of each name `m`
/// exports.
pub(super) fn owners(
    program: &Program,
    functions: &HashMap<(usize, TextSize), usize>,
    tops: &[usize],
) -> Owners {
    let mut owners = Owners::default();
    let mut imports = Vec::new();
    for (index, module) in program.modules.iter().enumerate() {
        for stmt in module.parsed.suite() {
            let mut names = Names::default();
            names.visit_stmt(stmt);
            let unit = match stmt {
                Stmt::FunctionDef(def) => functions[&(index, def.name.start())],
                _ => tops[index],
            };
            for name in names.found.into_iter().chain(names.globals) {
                owners.add(index, name, unit, None);
            }
            for attribute in names.attributes {
                if let Some(target) = program.module_of(index, &attribute.value) {
                    owners.add(target, attribute.attr.as_str(), unit, None);
                }
            }
            for call in names.calls {
                let Some((target, name)) = setattr(program, index, call) else {
                    continue;
                };
                match name {
                    Some(name) => owners.add(target, name, unit, None),
                    None => owners.add_star(target, (unit, spelling(program, index, call))),
                };
            }
            for (import, alias) in names.imports.into_iter().chain(names.global_imports) {
                let Some(source) = program.source_index(index, import) else {
                    if alias.name.as_str() == "*" {
                        let dots = ".".repeat(import.level as usize);
                        let from = import.module.as_deref().unwrap_or_default();
                        let written = format!("from {dots}{from} import *");
                        owners.add_star(index, (tops[index], written));
                    }
                    continue;
                };
                imports.push((
                    index,
                    program::bound_name(alias, true),
                    source,
                    alias.name.as_str(),
                ));
            }
        }
    }
    let exports: Vec<_> = program
        .modules
        .iter()
        .map(|module| Exports::of(module.parsed.suite()))
        .collect();
    let mut changed = true;
    while changed {
        changed = false;
        for &(module, name, source, original) in &imports {
            let found: Vec<_> = if original == "*" {
                if let Exports::Listed(names) = &exports[source] {
                    names
                        .iter()
                        .flat_map(|name| {
                            owners
                                .get(source, name)
                                .into_iter()
                                .map(|(unit, star)| (name.clone(), unit, star.map(str::to_owned)))
                        })
                        .collect()
                } else {
                    let stars = owners.stars.get(&source).cloned().unwrap_or_default();
                    for star in stars {
                        changed |= owners.add_star(module, star);
                    }
                    let names = owners.units.iter().filter(|((owner, name), _)| {
                        *owner == source && exports[source].contains(name)
                    });
                    names
                        .flat_map(|((_, name), units)| {
                            units
                                .iter()
                                .map(|(unit, star)| (name.clone(), *unit, star.clone()))
                        })
                        .collect()
                }
            } else {
                let units = owners.get(source, original).into_iter();
                units
                    .map(|(unit, star)| (name.to_owned(), unit, star.map(str::to_owned)))
                    .collect()
            };
            for (name, unit, star) in found {
                changed |= owners.add(module, &name, unit, star.as_deref());
                if original == "*" {
                    changed |= owners.add(module, &name, tops[module], None);
                }
            }
        }
    }
    owners
}

/// The names `global` statements declare directly in a function or class
/// body, outside the scopes nested in it.
pub(super) fn declared(body: &[Stmt]) -> Vec<&str> {
    struct Globals<'a>(Vec<&'a str>);
    impl<'a> Visitor<'a> for Globals<'a> {
        fn visit_stmt(&mut self, stmt: &'a Stmt) {
            match stmt {
                Stmt::Global(global) => {
                    self.0.extend(global.names.iter().map(Identifier::as_str));
                }
                Stmt::FunctionDef(_) | Stmt::ClassDef(_) => {}
                _ => visitor::walk_stmt(self, stmt),
            }
        }
    }
    let mut globals = Globals(Vec::new());
    globals.visit_body(body);
    globals.0
}

#[derive(Default)]
struct Names<'a> {
    /// The names stored or deleted in the visited scope.
    found: Vec<&'a str>,
    /// The names its `from` imports bind, with their statements.
    imports: Vec<Import<'a>>,
    /// The globals that scopes nested in it store or delete.
    globals: Vec<&'a str>,
    /// The globals that `from` imports in scopes nested in it bind.
    global_imports: Vec<Import<'a>>,
    /// The attributes stored or deleted anywhere in it, which may belong to
    /// modules.
    attributes: Vec<&'a ExprAttribute>,
    /// The calls anywhere in it with an object and a name, which may be to
    /// `setattr` or `delattr`.
    calls: Vec<&'a ExprCall>,
    /// Whether the visitor is in a comprehension's target, whose names bind
    /// in the comprehension's own scope.
    comprehension: bool,
}

type Import<'a> = (&'a StmtImportFrom, &'a Alias);

impl<'a> Names<'a> {
    // A function or class body binds a global only where it declares the
    // name `global` and stores or deletes it.
    fn visit_scope(&mut self, body: &'a [Stmt]) {
        let mut inner = Names::default();
        inner.visit_body(body);
        let declared = declared(body);
        let found = inner.found.into_iter();
        self.globals
            .extend(found.filter(|name| declared.contains(name)));
        self.globals.extend(inner.globals);
        let imports = inner.imports.into_iter();
        self.global_imports.extend(
            imports.filter(|(_, alias)| declared.contains(&program::bound_name(alias, true))),
        );
        self.global_imports.extend(inner.global_imports);
        self.attributes.extend(inner.attributes);
        self.calls.extend(inner.calls);
    }
}

impl<'a> Visitor<'a> for Names<'a> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(def) => {
                self.found.push(def.name.as_str());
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
                self.found.push(class.name.as_str());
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
                let names = import.names.iter();
                self.found
                    .extend(names.map(|alias| program::bound_name(alias, false)));
            }
            Stmt::ImportFrom(import) => {
                let names = import
                    .names
                    .iter()
                    .filter(|alias| alias.name.as_str() != "*");
                self.found
                    .extend(names.map(|alias| program::bound_name(alias, true)));
                self.imports
                    .extend(import.names.iter().map(|alias| (import, alias)));
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        match expr {
            Expr::Name(name) if binds(name.ctx) && !self.comprehension => {
                self.found.push(name.id.as_str());
            }
            Expr::Attribute(attribute) if binds(attribute.ctx) => {
                self.attributes.push(attribute);
            }
            // Only ty can tell which calls are to `setattr` or `delattr`.
            Expr::Call(call) if call.arguments.args.len() >= 2 => self.calls.push(call),
            _ => {}
        }
        visitor::walk_expr(self, expr);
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
        self.found
            .extend(inner.name.as_ref().map(Identifier::as_str));
        visitor::walk_except_handler(self, handler);
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        let name = match pattern {
            Pattern::MatchAs(pattern) => pattern.name.as_ref(),
            Pattern::MatchStar(pattern) => pattern.name.as_ref(),
            Pattern::MatchMapping(pattern) => pattern.rest.as_ref(),
            _ => None,
        };
        self.found.extend(name.map(Identifier::as_str));
        visitor::walk_pattern(self, pattern);
    }
}

/// Whether an expression context stores or deletes a name.
pub(super) fn binds(context: ExprContext) -> bool {
    matches!(context, ExprContext::Store | ExprContext::Del)
}

/// The program module whose attribute a call to the builtin `setattr` or
/// `delattr` binds, and the attribute's name when the call spells it as a
/// literal.
pub(super) fn setattr<'a>(
    program: &Program,
    module: usize,
    call: &'a ExprCall,
) -> Option<(usize, Option<&'a str>)> {
    let [object, name, ..] = &*call.arguments.args else {
        return None;
    };
    let model = &program.modules[module].model;
    let db = model.db();
    let ty @ Type::FunctionLiteral(_) = call.func.inferred_type(model)? else {
        return None;
    };
    let definition = ty
        .definition(db, &model.program_environment())?
        .definition()?;
    let builtins = model.resolve_module(Some("builtins"), 0)?.file(db)?;
    let function = definition.name(db);
    let builtin = definition.file(db) == builtins
        && matches!(function.as_deref(), Some("setattr" | "delattr"));
    let target = program.module_of(module, object).filter(|_| builtin)?;
    let name = match name {
        Expr::StringLiteral(string) => Some(string.value.to_str()),
        _ => None,
    };
    Some((target, name))
}

/// An expression's source text, on one line.
pub(super) fn spelling(program: &Program, module: usize, expr: &impl Ranged) -> String {
    let model = &program.modules[module].model;
    let text = source::source_text(model.db(), model.file());
    let text = &text[expr.range()];
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}
