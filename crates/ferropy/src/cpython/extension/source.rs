use std::{collections::HashSet, iter, ops::Range};

use proc_macro2::TokenStream;
use quote::quote;
use ruff_db::{files::File, source};
use ruff_python_ast::{
    Expr, ExprContext, Stmt,
    visitor::{self, Visitor},
};
use ruff_text_size::Ranged as _;

use crate::{
    diagnostics::Report,
    exports,
    program::{self, Program, Source},
    syntax::Unsupported,
};

struct Scope<'a> {
    report: &'a mut Report,
    file: File,
    depth: usize,
    functions: HashSet<&'a str>,
}

struct Markers<'a, 'db> {
    report: &'a mut Report,
    program: &'a Program<'db>,
}

impl<'a> Visitor<'a> for Markers<'_, '_> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        let model = &self.program.modules[0].model;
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

impl<'a> Visitor<'a> for Scope<'_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        let construct = match stmt {
            Stmt::ClassDef(_) => Some("a class in a native extension"),
            Stmt::FunctionDef(_) if self.depth != 0 => Some("a function defined in a module block"),
            Stmt::FunctionDef(_) => return,
            _ => None,
        };
        if let Some(construct) = construct {
            self.report.add(
                self.file,
                stmt.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
            return;
        }
        self.depth += 1;
        visitor::walk_stmt(self, stmt);
        self.depth -= 1;
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Name(name) = expr
            && name.ctx != ExprContext::Load
            && self.functions.contains(name.id.as_str())
        {
            self.report.add(
                self.file,
                expr.range(),
                "unsupported-syntax",
                Unsupported::new(
                    "rebinding a compiled function during module initialization",
                    false,
                )
                .message(),
            );
        }
        visitor::walk_expr(self, expr);
    }
}

pub(super) fn validate(program: &Program, report: &mut Report) {
    let module = &program.modules[0];
    Markers { report, program }.visit_body(module.parsed.suite());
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
        file: module.model.file(),
        depth: 0,
        functions,
    }
    .visit_body(module.parsed.suite());
    for stmt in program::import_statements(module.parsed.suite(), program::Reach::Runtime) {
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
            if matches!(
                program.source(0, name, level),
                Source::FirstParty | Source::Entry | Source::Stub(_)
            ) {
                let construct = format!(
                    "a first-party import in a native extension: `{}`",
                    name.unwrap_or(".")
                );
                report.add(
                    module.model.file(),
                    stmt.range(),
                    "unsupported-syntax",
                    Unsupported::new(construct, false).message(),
                );
            }
        }
    }
}

pub(super) fn embedded(program: &Program) -> TokenStream {
    let module = &program.modules[0];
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
    for stmt in program::import_statements(module.parsed.suite(), program::Reach::Runtime) {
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
    let marker = exports::SOURCE;
    let filename = module.path.as_str();
    let original = source::source_text(module.model.db(), module.model.file());
    let size = original.len();
    let lines: Vec<_> = original.lines().map(|line| format!("{line}\n")).collect();
    quote! {
        py.import("linecache")?.getattr("cache")?.set_item(#filename, (#size, py.None(), vec![#(#lines),*], #filename))?;
        let builtins = py.import("builtins")?;
        let marker = PyModule::new(py, "ferropy")?;
        let flags = PyDict::new(py);
        flags.set_item("dont_inherit", true)?;
        flags.set_item("optimize", optimize)?;
        let code = builtins.getattr("compile")?.call((#marker, "<ferropy>", "exec"), Some(&flags))?;
        builtins.getattr("exec")?.call1((code, marker.dict()))?;
        globals.set_item(#key, marker)?;
        let code = builtins.getattr("compile")?.call((#text, #filename, "exec"), Some(&flags))?;
        builtins.getattr("exec")?.call1((code, &globals))?;
        globals.del_item(#key)?;
    }
}
