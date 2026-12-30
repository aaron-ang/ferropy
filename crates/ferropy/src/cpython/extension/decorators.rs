//! Reject the decorators that an extension cannot run.
//!
//! An extension gives a decorator the object that stands for the native
//! function, which is not a Python function. Only the decorators listed here
//! treat the two alike.

use ruff_python_ast::{Expr, Stmt};
use ruff_text_size::{Ranged as _, TextRange};
use ty_python_semantic::SemanticModel;

use crate::{
    analysis::{self, aliases::InferredType as _},
    marker,
    program::Program,
    units,
};

/// The name of each function and method that has a decorator other than a
/// lone native marker, with its module.
pub(super) fn unsupported(program: &Program) -> Vec<(usize, TextRange)> {
    let mut found = Vec::new();
    for (index, module) in program.modules.iter().enumerate() {
        let model = &module.model;
        for stmt in module.parsed.suite() {
            match stmt {
                Stmt::FunctionDef(def)
                    if !def.decorator_list.is_empty() && !marker::marked(program, index, def) =>
                {
                    found.push((index, def.name.range()));
                }
                Stmt::ClassDef(class) => {
                    let methods = units::methods(class).filter(|def| {
                        !marker::marked(program, index, def)
                            && !def
                                .decorator_list
                                .iter()
                                .all(|decorator| kept(model, &decorator.expression))
                    });
                    found.extend(methods.map(|def| (index, def.name.range())));
                }
                _ => {}
            }
        }
    }
    found
}

// Whether a method's decorator only calls what it is given: a builtin
// descriptor, a library decorator that returns the function it is given, or
// an accessor of a property.
fn kept(model: &SemanticModel, expr: &Expr) -> bool {
    analysis::builtin(model, expr, "staticmethod")
        || analysis::builtin(model, expr, "classmethod")
        || library(model, expr, &["builtins"], "property")
        || library(model, expr, &["abc"], "abstractmethod")
        || library(model, expr, &["typing", "typing_extensions"], "final")
        || library(model, expr, &["typing", "typing_extensions"], "override")
        || library(model, expr, &["functools"], "cached_property")
        || accessor(model, expr)
}

// Whether `expr` is the `setter`, `getter` or `deleter` method of a property.
// ty types a property as a property instance rather than a class instance,
// so the method is the check: builtins defines it on `property` alone.
fn accessor(model: &SemanticModel, expr: &Expr) -> bool {
    let Expr::Attribute(attribute) = expr else {
        return false;
    };
    matches!(attribute.attr.as_str(), "setter" | "getter" | "deleter")
        && library(model, expr, &["builtins"], attribute.attr.as_str())
}

// Whether ty resolves `expr` to the definition `name` of one of `modules`,
// so that an alias or a re-export counts as the library's own.
fn library(model: &SemanticModel, expr: &Expr, modules: &[&str], name: &str) -> bool {
    let db = model.db();
    let Some(definition) = expr
        .inferred_type(model)
        .and_then(|ty| ty.definition(db, &model.program_environment()))
        .and_then(|definition| definition.definition())
    else {
        return false;
    };
    definition.name(db).as_deref() == Some(name)
        && modules.iter().any(|module| {
            model
                .resolve_module(Some(module), 0)
                .and_then(|resolved| resolved.file(db))
                == Some(definition.file(db))
        })
}
