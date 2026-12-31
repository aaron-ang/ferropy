use std::{collections::HashSet, iter, ops::Range};

use proc_macro2::TokenStream;
use quote::quote;
use ruff_db::{files::File, source};
use ruff_python_ast::{
    ExceptHandler, Expr, ExprContext, Identifier, MappingPatternItem, Pattern, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged as _, TextRange};

use crate::{
    diagnostics::Report,
    exports,
    program::{self, Program, Source},
    syntax::Unsupported,
};

struct Markers<'a, 'db> {
    report: &'a mut Report,
    program: &'a Program<'db>,
    module: usize,
}

impl<'a> Visitor<'a> for Markers<'_, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        let model = &self.program.modules[self.module].model;
        if let Expr::Attribute(attr) = expr
            && !attr.ctx.is_load()
            && exports::module(self.program, model, &attr.value)
        {
            self.report.add(
                model.file(),
                expr.range(),
                "unsupported-syntax",
                Unsupported::new("assigning to another module's attribute", false).message(),
            );
        }
        visitor::walk_expr(self, expr);
    }
}

/// The kind of statement that encloses the one a visitor reaches, innermost
/// last. The module starts with `Module`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Enclosing {
    Module,
    Class,
    Block,
}

/// The methods that `CPython` converts only when they are Python functions.
const DESCRIPTORS: [&str; 3] = ["__new__", "__init_subclass__", "__class_getitem__"];

/// The decorators that bind each function and method, which the module's
/// tree gains before it runs.
const DECORATE: &str = include_str!("decorate.py");

struct Scope<'a> {
    report: &'a mut Report,
    program: &'a Program<'a>,
    module: usize,
    file: File,
    enclosing: Vec<Enclosing>,
    functions: HashSet<&'a str>,
}

impl Scope<'_> {
    fn reject(&mut self, range: TextRange, construct: &str) {
        self.report.add(
            self.file,
            range,
            "unsupported-syntax",
            Unsupported::new(construct, false).message(),
        );
    }

    fn classes(&self) -> usize {
        self.enclosing
            .iter()
            .filter(|&&kind| kind == Enclosing::Class)
            .count()
    }

    fn parent(&self) -> Enclosing {
        *self.enclosing.last().expect("the module scope")
    }

    // A class body is its own scope, so its names never rebind a module
    // function.
    fn in_class(&self) -> bool {
        self.classes() != 0
    }

    fn descriptor_binding(&mut self, name: &str, range: TextRange) {
        if DESCRIPTORS.contains(&name) {
            self.reject(range, &format!("assigning `{name}` in a class body"));
        }
    }
}

impl<'a> Visitor<'a> for Scope<'_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::ClassDef(class) => {
                if self.parent() == Enclosing::Block && self.classes() == 0 {
                    self.reject(stmt.range(), "a class defined in a module block");
                    return;
                }
                if self.parent() == Enclosing::Module
                    && self.functions.contains(class.name.as_str())
                {
                    self.reject(
                        stmt.range(),
                        "rebinding a compiled function during module initialization",
                    );
                    return;
                }
                if self.parent() != Enclosing::Module
                    && exports::marked_class(self.program, self.module, class)
                {
                    self.reject(stmt.range(), "export marker on a nested class");
                }
                if self.in_class() {
                    self.descriptor_binding(class.name.as_str(), class.name.range());
                }
                for decorator in &class.decorator_list {
                    self.visit_decorator(decorator);
                }
                if let Some(arguments) = &class.arguments {
                    self.visit_arguments(arguments);
                }
                self.enclosing.push(Enclosing::Class);
                self.visit_body(&class.body);
                self.enclosing.pop();
            }
            Stmt::FunctionDef(_) => match (self.parent(), self.classes()) {
                (Enclosing::Module, _) | (Enclosing::Class, 1) => {}
                (Enclosing::Block, 0) => {
                    self.reject(stmt.range(), "a function defined in a module block");
                }
                (Enclosing::Block, _) => {
                    self.reject(stmt.range(), "a function defined in a class block");
                }
                (Enclosing::Class, _) => {
                    self.reject(stmt.range(), "a function in a nested class");
                }
            },
            Stmt::Global(global) if self.in_class() => {
                for name in &global.names {
                    if self.functions.contains(name.as_str()) {
                        self.reject(
                            stmt.range(),
                            "rebinding a compiled function during module initialization",
                        );
                    }
                }
            }
            Stmt::Import(import) if self.in_class() => {
                for alias in &import.names {
                    let bound = alias
                        .asname
                        .as_ref()
                        .map_or(alias.name.split('.').next().unwrap_or_default(), |name| {
                            name.as_str()
                        });
                    self.descriptor_binding(bound, stmt.range());
                }
            }
            Stmt::ImportFrom(import) if self.in_class() => {
                for alias in &import.names {
                    let bound = alias
                        .asname
                        .as_ref()
                        .map_or(alias.name.as_str(), |name| name.as_str());
                    self.descriptor_binding(bound, stmt.range());
                }
            }
            _ => {
                self.enclosing.push(Enclosing::Block);
                visitor::walk_stmt(self, stmt);
                self.enclosing.pop();
            }
        }
    }

    fn visit_except_handler(&mut self, handler: &'a ExceptHandler) {
        let ExceptHandler::ExceptHandler(named) = handler;
        if let Some(name) = &named.name
            && self.in_class()
        {
            self.descriptor_binding(name.as_str(), name.range());
        }
        visitor::walk_except_handler(self, handler);
    }

    fn visit_pattern(&mut self, pattern: &'a Pattern) {
        if self.in_class() {
            let captures: Vec<&Identifier> = match pattern {
                Pattern::MatchAs(capture) => capture.name.iter().collect(),
                Pattern::MatchStar(capture) => capture.name.iter().collect(),
                Pattern::MatchMapping(mapping) => mapping
                    .items
                    .iter()
                    .filter_map(|item| match item {
                        MappingPatternItem::Rest(name) => Some(name),
                        MappingPatternItem::KeyPatternPair { .. } => None,
                    })
                    .collect(),
                _ => Vec::new(),
            };
            for name in captures {
                self.descriptor_binding(name.as_str(), name.range());
            }
        }
        visitor::walk_pattern(self, pattern);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr
            && name.ctx != ExprContext::Load
        {
            if self.in_class() {
                if name.ctx == ExprContext::Store {
                    self.descriptor_binding(name.id.as_str(), expr.range());
                }
            } else if self.functions.contains(name.id.as_str()) {
                self.reject(
                    expr.range(),
                    "rebinding a compiled function during module initialization",
                );
            }
        }
        visitor::walk_expr(self, expr);
    }
}

pub(super) fn validate(program: &Program, report: &mut Report) {
    if let exports::Selection::Computed(range) = program.exports {
        report.add(
            program.modules[0].model.file(),
            range,
            "unsupported-syntax",
            Unsupported::new(exports::COMPUTED_DUNDER_ALL, false).message(),
        );
    }
    for module in 0..program.modules.len() {
        validate_module(program, module, report);
    }
}

fn validate_module(program: &Program, index: usize, report: &mut Report) {
    let module = &program.modules[index];
    Markers {
        report,
        program,
        module: index,
    }
    .visit_body(module.parsed.suite());
    let mut functions = HashSet::new();
    for stmt in module.parsed.suite() {
        if let Stmt::FunctionDef(def) = stmt
            && !functions.insert(def.name.as_str())
        {
            report.add(
                module.model.file(),
                def.name.range(),
                "unsupported-syntax",
                Unsupported::new("multiple definitions of a compiled function", false).message(),
            );
        }
    }
    Scope {
        report,
        program,
        module: index,
        file: module.model.file(),
        enclosing: vec![Enclosing::Module],
        functions,
    }
    .visit_body(module.parsed.suite());
    Entries {
        report,
        program,
        module: index,
    }
    .visit_body(module.parsed.suite());
    imports(program, index, report);
}

// Attributes of the entry module's object, which has only its public names.
// A submodule is one of them, because importing the submodule binds it.
struct Entries<'a, 'db> {
    report: &'a mut Report,
    program: &'a Program<'db>,
    module: usize,
}

impl<'a> Visitor<'a> for Entries<'_, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Attribute(attr) = expr
            && self.program.module_of(self.module, &attr.value) == Some(0)
            && !is_submodule(self.program, attr.attr.as_str())
        {
            let construct = format!("using the entry module's attribute `{}`", attr.attr);
            self.report.add(
                self.program.modules[self.module].model.file(),
                expr.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
        }
        visitor::walk_expr(self, expr);
    }
}

// Whether the entry is a package with a submodule named `name`.
fn is_submodule(program: &Program, name: &str) -> bool {
    let entry = program.modules[0].name.as_str();
    program.modules.iter().any(|module| {
        module
            .name
            .strip_prefix(entry)
            .and_then(|rest| rest.strip_prefix('.'))
            == Some(name)
    })
}

// Imports of first-party modules. The entry module is not imported, except
// for submodules named by `from` of a package.
fn imports(program: &Program, index: usize, report: &mut Report) {
    let module = &program.modules[index];
    let model = &module.model;
    let db = model.db();
    let package = program.modules[0].path.file_stem() == Some("__init__");
    for (stmt, _) in program::runtime_imports(module.parsed.suite(), &module.dead) {
        let names = match stmt {
            Stmt::Import(import) => import
                .names
                .iter()
                .map(|alias| (Some(alias.name.as_str()), 0))
                .collect::<Vec<_>>(),
            Stmt::ImportFrom(import) => vec![(import.module.as_deref(), import.level)],
            _ => Vec::new(),
        };
        for (name, level) in names {
            let construct = match program.source(index, name, level) {
                Source::Entry => {
                    let submodules = match stmt {
                        Stmt::ImportFrom(import) => {
                            package
                                && import
                                    .names
                                    .iter()
                                    .all(|alias| is_submodule(program, alias.name.as_str()))
                        }
                        _ => false,
                    };
                    if submodules {
                        continue;
                    }
                    "importing the entry module".to_owned()
                }
                Source::Stub(name) => format!("importing `{name}` from a stub file"),
                Source::Skipped(name) => unparsable(&name),
                Source::FirstParty => {
                    let target = model
                        .resolve_module(name, level)
                        .and_then(|resolved| resolved.file(db))
                        .and_then(|file| program.module_index(file));
                    match target {
                        Some(target) if !program.modules[target].parsed.has_valid_syntax() => {
                            unparsable(program.modules[target].name.as_str())
                        }
                        _ => continue,
                    }
                }
                Source::Inert | Source::Library(_) | Source::External(_) | Source::Unresolved => {
                    continue;
                }
            };
            report.add(
                model.file(),
                stmt.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
        }
    }
}

// The message that `validation` gives an import of a module that does not parse.
fn unparsable(name: &str) -> String {
    format!("importing `{name}`, which does not parse,")
}

/// Run the module's source, where each function and method that
/// `functions` names, by the line of its `def` and its index, has the
/// decorator that binds it to its native function as Python creates it.
/// What the module then stores elsewhere, such as an alias, a default or an
/// item of a container, is the object that callers get.
pub(super) fn embedded(
    program: &Program,
    module: usize,
    functions: &[(usize, usize)],
) -> TokenStream {
    let bundled = &program.modules[module];
    let marker = exports::SOURCE;
    let (text, key) = without_marker(program, module);
    let indices = functions
        .iter()
        .map(|(line, index)| quote!(indices.set_item(#line, #index)?;));
    // The entry runs under its build path. A bundled module runs under the
    // file its spec names, beside the extension.
    let filename = if module == 0 {
        let path = bundled.path.as_str();
        quote!(let filename = #path.to_owned();)
    } else {
        quote!(let filename: String = module.getattr("__file__")?.extract()?;)
    };
    let original = source::source_text(bundled.model.db(), bundled.model.file());
    let size = original.len();
    let lines: Vec<_> = original.lines().map(|line| format!("{line}\n")).collect();
    quote! {
        #filename
        py.import("linecache")?.getattr("cache")?.set_item(&filename, (#size, py.None(), vec![#(#lines),*], &filename))?;
        let builtins = py.import("builtins")?;
        let marker = PyModule::new(py, "ferropy")?;
        let flags = PyDict::new(py);
        flags.set_item("dont_inherit", true)?;
        flags.set_item("optimize", optimize)?;
        let code = builtins.getattr("compile")?.call((#marker, "<ferropy>", "exec"), Some(&flags))?;
        builtins.getattr("exec")?.call1((code, marker.dict()))?;
        let bind = PyCFunction::new_closure(py, None, None, move |args, _| {
            let (index, function) = args.extract::<(usize, Bound<'_, PyAny>)>()?;
            native(optimize, index, &function)
        })?;
        marker.add("implicit", PyCFunction::new_closure(py, None, None, |args, _| {
            let (value,) = args.extract::<(Bound<'_, PyAny>,)>()?;
            extension::implicit(&value).map(Bound::unbind)
        })?)?;
        globals.set_item(#key, &marker)?;
        // Inserted text would move the lines that the module's code records,
        // so the decorators join its syntax tree instead.
        let parse = PyDict::new(py);
        parse.set_item("dont_inherit", true)?;
        parse.set_item("flags", py.import("_ast")?.getattr("PyCF_ONLY_AST")?)?;
        let tree = builtins.getattr("compile")?.call((#text, &filename, "exec"), Some(&parse))?;
        let indices = PyDict::new(py);
        #(#indices)*
        let helper = PyDict::new(py);
        let decorate = builtins.getattr("compile")?.call1((#DECORATE, "<ferropy>", "exec"))?;
        builtins.getattr("exec")?.call1((decorate, &helper))?;
        helper.as_any().get_item("install")?.call1((&marker, bind))?;
        let tree = helper.as_any().get_item("decorate")?.call1((tree, indices, #key))?;
        let code = builtins.getattr("compile")?.call((tree, &filename, "exec"), Some(&flags))?;
        builtins.getattr("exec")?.call1((code, &globals))?;
        globals.del_item(#key)?;
    }
}

// The module's text with its uses of the marker package replaced by the
// second string, a name that the module does not use.
fn without_marker(program: &Program, index: usize) -> (String, String) {
    let module = &program.modules[index];
    let mut text = source::source_text(module.model.db(), module.model.file()).to_string();
    let mut key = "__ferropy_marker__".to_owned();
    while text.contains(&key) {
        key.push('_');
    }
    let resolves = |name: Option<&str>, level| {
        module
            .model
            .resolve_module(name, level)
            .is_some_and(|resolved| resolved.file(module.model.db()) == Some(program.export_stub))
    };
    let mut replacements = Vec::new();
    for (stmt, _) in program::runtime_imports(module.parsed.suite(), &module.dead) {
        let replacement = match stmt {
            Stmt::Import(import) => {
                let mut imports = Vec::new();
                let mut changed = false;
                for alias in &import.names {
                    if resolves(Some(&alias.name), 0) {
                        let binding = alias
                            .asname
                            .as_ref()
                            .map_or(alias.name.as_str(), |name| name.as_str());
                        imports.push(format!("{binding} = {key}"));
                        changed = true;
                    } else {
                        let suffix = alias
                            .asname
                            .as_ref()
                            .map_or_else(String::new, |name| format!(" as {name}"));
                        imports.push(format!("import {}{suffix}", alias.name));
                    }
                }
                changed.then(|| imports.join("; "))
            }
            Stmt::ImportFrom(import) if resolves(import.module.as_deref(), import.level) => Some(
                import
                    .names
                    .iter()
                    .map(|alias| {
                        let binding = alias
                            .asname
                            .as_ref()
                            .map_or(alias.name.as_str(), |name| name.as_str());
                        let binding = if binding == "*" { "export" } else { binding };
                        let name = if alias.name.as_str() == "*" {
                            "export"
                        } else {
                            alias.name.as_str()
                        };
                        format!("{binding} = {key}.{name}")
                    })
                    .collect::<Vec<_>>()
                    .join("; "),
            ),
            _ => None,
        };
        if let Some(mut replacement) = replacement {
            let original = &text[stmt.range()];
            replacement.extend(iter::repeat_n(
                '\n',
                original.bytes().filter(|&byte| byte == b'\n').count(),
            ));
            replacements.push((stmt.range(), replacement));
        }
    }
    replacements.sort_by_key(|(range, _)| range.start());
    for (range, replacement) in replacements.into_iter().rev() {
        text.replace_range(Range::<usize>::from(range), &replacement);
    }
    (text, key)
}
