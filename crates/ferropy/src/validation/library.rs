//! Check what a library build exports.

use std::ptr;

use ruff_python_ast::Stmt;
use ruff_text_size::Ranged;

use crate::{
    analysis::{self, aliases::InferredType, decorators},
    diagnostics::Report,
    exports, marker,
    program::{self, Program},
    rust_type,
    syntax::Unsupported,
};

// Rust cannot spell some Python names, and `__import__` is the initializer.
// A failed import leaves the partial module alive for its cycle, while a
// library resets its state.
pub(super) fn check_library(program: &Program, report: &mut Report) {
    let entry = &program.modules[0];
    if let exports::Selection::Computed(range) = program.exports {
        report.add(
            entry.model.file(),
            range,
            "unsupported-syntax",
            Unsupported::new(exports::COMPUTED_DUNDER_ALL, false).message(),
        );
    }
    for stmt in entry.parsed.suite() {
        if let Stmt::FunctionDef(def) = stmt
            && exports::selected(program, def)
            && decorators::decorated(program, 0, def)
            && !analysis::unreachable(&entry.model, stmt.range())
        {
            let construct = "decorator on a function that a library build exports";
            report.add(
                entry.model.file(),
                def.name.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
        }
    }
    for def in exports::functions(program).filter(|def| def.is_async) {
        let construct = "`async` function that a library build exports";
        report.add(
            entry.model.file(),
            def.name.range(),
            "unsupported-syntax",
            Unsupported::new(construct, true).message(),
        );
    }
    for stmt in entry.parsed.suite() {
        if let Stmt::FunctionDef(def) = stmt
            && exports::selected(program, def)
            && matches!(
                def.name.as_str(),
                "_" | "self" | "super" | "crate" | "Self" | "__import__"
            )
            && !analysis::unreachable(&entry.model, stmt.range())
        {
            let construct = format!("a library function named `{}`", def.name);
            report.add(
                entry.model.file(),
                def.name.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
        }
    }
    check_exported_types(program, report);
    let suite = entry.parsed.suite();
    for def in analysis::scope_functions(&entry.model, suite) {
        let top_level = suite
            .iter()
            .any(|stmt| matches!(stmt, Stmt::FunctionDef(top) if ptr::eq(top, def)));
        // The module check reports a marked def in a block.
        if !top_level && exports::selected(program, def) && !marker::marked(program, 0, def) {
            let construct = format!("a library function `{}` defined in a block", def.name);
            report.add(
                entry.model.file(),
                def.name.range(),
                "unsupported-syntax",
                Unsupported::new(construct, false).message(),
            );
        }
    }
    for (index, module) in program.modules.iter().enumerate() {
        if !module.cyclic {
            continue;
        }
        let closing = program::import_statements(module.parsed.suite(), program::Reach::All)
            .into_iter()
            .filter(|stmt| !analysis::unreachable(&module.model, stmt.range()))
            .find(|stmt| {
                let targets = match stmt {
                    Stmt::Import(import) => import
                        .names
                        .iter()
                        .flat_map(|alias| program.import_alias(index, alias))
                        .collect(),
                    Stmt::ImportFrom(import) => program.import_from(index, import),
                    _ => Vec::new(),
                };
                targets.iter().any(|&target| program.modules[target].cyclic)
            });
        if let Some(stmt) = closing {
            report.add(
                module.model.file(),
                stmt.range(),
                "import-cycle",
                Unsupported::new("an import cycle in a library", false).message(),
            );
        }
    }
}

// The crate does not export the program's classes, so an exported function
// cannot take or return their objects.
fn check_exported_types(program: &Program, report: &mut Report) {
    let entry = &program.modules[0];
    let model = &entry.model;
    let environment = model.program_environment();
    for def in entry
        .parsed
        .suite()
        .iter()
        .filter_map(Stmt::as_function_def_stmt)
    {
        if !exports::selected(program, def) || analysis::unreachable(model, def.range()) {
            continue;
        }
        let parameters = def.parameters.iter_non_variadic_params();
        let annotations = parameters
            .filter_map(|param| param.parameter.annotation.as_deref())
            .chain(def.returns.as_deref());
        for annotation in annotations {
            let parts = match analysis::callable_annotation(model, annotation) {
                Some(callable) => {
                    let params = callable.params.unwrap_or_default().iter();
                    params.chain([callable.returns]).collect()
                }
                None => vec![annotation],
            };
            for part in parts {
                let classes = program.classes.scope(None);
                if part.inferred_type(model).is_some_and(|ty| {
                    rust_type::holds_object(model.db(), &environment, classes, ty)
                }) {
                    let construct = "an object in the signature of a library function";
                    report.add(
                        model.file(),
                        part.range(),
                        "unsupported-type",
                        Unsupported::new(construct, true).message(),
                    );
                }
            }
        }
    }
}
