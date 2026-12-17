//! Reject reads of `TYPE_CHECKING` that ty decides differently from the
//! interpreter.
//!
//! ty types a name or attribute called `TYPE_CHECKING` as `True` wherever
//! its value flows, takes a test of it as always true, and treats the code
//! the interpreter runs instead as unreachable, which the emitter drops. The
//! only read that runs the same either way is the test of an `if` without
//! other branches whose body only imports names bound nowhere else in their
//! scope: no code depends on whether it ran.

use std::collections::HashMap;

use ruff_db::parsed::ParsedModuleRef;
use ruff_python_ast::{
    Expr, Stmt, StmtIf,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::{
    FileScopeId, ProgramFile, definition::DefinitionKind, place::ScopedPlaceId, semantic_index,
};
use ty_python_semantic::SemanticModel;

use crate::{analysis, diagnostics::Report, program, syntax::Unsupported};

const NAME: &str = "TYPE_CHECKING";

/// Report each read of `TYPE_CHECKING` in `parsed` other than the test of
/// an `if` that only imports, and each import of it under another name.
pub(super) fn check(model: &SemanticModel, parsed: &ParsedModuleRef, report: &mut Report) {
    let mut reads = Reads {
        model,
        bindings: bindings(model, parsed),
        report,
    };
    reads.visit_body(parsed.suite());
}

/// A binding's scope, the range of its target, and whether its scope
/// declares the name `global` or `nonlocal`, so that it binds an outer scope.
type Binding = (FileScopeId, TextRange, bool);

// The bindings of each name in the module, in every scope.
fn bindings(model: &SemanticModel, parsed: &ParsedModuleRef) -> HashMap<String, Vec<Binding>> {
    let db: &dyn ty_python_core::Db = model.db();
    let index = semantic_index(db, model.program_file());
    let mut bindings: HashMap<String, Vec<Binding>> = HashMap::new();
    for scope in index.scope_ids() {
        let scope = scope.file_scope_id(db);
        for (_, definition, _) in index.use_def_map(db, scope).definitions_with_usage() {
            let ScopedPlaceId::Symbol(symbol) = definition.place(db) else {
                continue;
            };
            let kind = definition.kind(db);
            if matches!(
                kind,
                DefinitionKind::LoopHeader(_) | DefinitionKind::NestedBindings(_)
            ) {
                continue;
            }
            let symbol = index.place_table(scope).symbol(symbol);
            let outer = symbol.is_global() || symbol.is_nonlocal();
            bindings
                .entry(symbol.name().to_string())
                .or_default()
                .push((scope, kind.target_range(parsed), outer));
        }
    }
    bindings
}

struct Reads<'a, 'db> {
    model: &'a SemanticModel<'db>,
    bindings: HashMap<String, Vec<Binding>>,
    report: &'a mut Report,
}

impl Reads<'_, '_> {
    fn reject(&mut self, range: TextRange, construct: &str) {
        if analysis::unreachable(self.model, range) {
            return;
        }
        self.report.add(
            self.model.file(),
            range,
            "unsupported-syntax",
            Unsupported::new(construct, false).message(),
        );
    }

    // Whether `block` is an `if TYPE_CHECKING:` without other branches whose
    // body only imports.
    fn only_imports(block: &StmtIf) -> bool {
        program::is_type_checking(&block.test)
            && block.elif_else_clauses.is_empty()
            && block
                .body
                .iter()
                .all(|stmt| matches!(stmt, Stmt::Import(_) | Stmt::ImportFrom(_)))
    }

    // Whether a name that `block` binds is a builtin or has another binding
    // in its scope, or in a scope that declares it `global` or `nonlocal`.
    // ty takes the block as always run, so it would see the imported value
    // where the interpreter keeps the other.
    fn rebinds(&self, block: &StmtIf) -> bool {
        let range = block.range();
        self.bindings.iter().any(|(name, bindings)| {
            bindings
                .iter()
                .filter(|(_, target, _)| range.contains_range(*target))
                .any(|(scope, target, _)| {
                    self.builtin(name)
                        || bindings.iter().any(|(other, other_target, outer)| {
                            other_target != target && (other == scope || *outer)
                        })
                })
        })
    }

    // Whether `builtins` exports `name`. Its stub's own imports, such as
    // `Any`, are not builtins at runtime.
    fn builtin(&self, name: &str) -> bool {
        let db: &dyn ty_python_core::Db = self.model.db();
        let Some(file) = self
            .model
            .resolve_module(Some("builtins"), 0)
            .and_then(|module| module.file(db))
        else {
            return false;
        };
        let builtins = ProgramFile::new(db, file, self.model.program_file().program(db));
        let index = semantic_index(db, builtins);
        let scope = FileScopeId::global();
        let Some(symbol) = index.place_table(scope).symbol_id(name) else {
            return false;
        };
        index
            .use_def_map(db, scope)
            .definitions_with_usage()
            .any(|(_, definition, _)| {
                definition.place(db) == ScopedPlaceId::Symbol(symbol)
                    && definition.is_reexported(db)
            })
    }
}

impl<'a> Visitor<'a> for Reads<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::If(block) if Self::only_imports(block) => {
                if self.rebinds(block) {
                    self.reject(
                        block.test.range(),
                        "an `if TYPE_CHECKING:` that imports a name bound elsewhere",
                    );
                }
                self.visit_body(&block.body);
                return;
            }
            Stmt::ImportFrom(import) => {
                for alias in &import.names {
                    if alias.name.as_str() == NAME
                        && alias
                            .asname
                            .as_ref()
                            .is_some_and(|name| name.as_str() != NAME)
                    {
                        self.reject(
                            alias.range(),
                            "importing `TYPE_CHECKING` under another name",
                        );
                    }
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }

    fn visit_expr(&mut self, expr: &'a Expr) {
        let read = match expr {
            Expr::Name(name) => name.ctx.is_load() && name.id == NAME,
            Expr::Attribute(attribute) => {
                attribute.ctx.is_load() && attribute.attr.as_str() == NAME
            }
            _ => false,
        };
        if read {
            self.reject(
                expr.range(),
                "reading `TYPE_CHECKING` other than in the test of an `if` that only imports",
            );
        }
        visitor::walk_expr(self, expr);
    }
}
