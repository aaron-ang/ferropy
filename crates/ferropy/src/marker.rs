//! The `@ferropy.native` marker, which requires a function to run as native
//! code, and the `ferropy` package that provides it.

mod runtime;

use std::{collections::HashSet, ptr};

use ruff_db::system::SystemPathBuf;
use ruff_python_ast::{
    Decorator, Expr, Stmt, StmtFunctionDef,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_semantic::{SemanticModel, types::Type};

use self::runtime::Binding;
use crate::analysis::aliases::InferredType;
use crate::db::TranspilerDb;
use crate::diagnostics::Report;
use crate::program::{self, Program};
use crate::syntax::Unsupported;

pub(crate) const SOURCE: &str = include_str!("../python/ferropy/__init__.py");

#[derive(Default)]
pub(crate) struct Embedded {
    pub(crate) roots: Vec<SystemPathBuf>,
    pub(crate) files: Vec<(&'static str, &'static str)>,
}

pub(crate) fn embedded(db: &TranspilerDb, programs: &[Program]) -> Embedded {
    if programs.iter().any(imported) {
        Embedded {
            roots: vec![db.embedded_root()],
            files: vec![("ferropy/__init__.py", SOURCE)],
        }
    } else {
        Embedded::default()
    }
}

/// Report whether `expr` is the marker.
pub(crate) fn marker(program: &Program, model: &SemanticModel, expr: &Expr) -> bool {
    let db = model.db();
    expr.inferred_type(model)
        .and_then(|ty| ty.definition(db, &model.program_environment()))
        .and_then(|definition| definition.definition())
        .is_some_and(|definition| {
            definition.file(db) == program.marker_stub
                && definition.name(db).as_deref() == Some("native")
        })
}

/// Report whether `expr` is the `ferropy` module.
pub(crate) fn module(program: &Program, model: &SemanticModel, expr: &Expr) -> bool {
    matches!(
        expr.inferred_type(model),
        Some(Type::ModuleLiteral(literal))
            if literal.module(model.db()).file(model.db()) == Some(program.marker_stub)
    )
}

/// Report whether the marker is the only decorator of `def`, a top-level
/// function or a method.
pub(crate) fn marked(program: &Program, module: usize, def: &StmtFunctionDef) -> bool {
    def.decorator_list.len() == 1
        && marker(
            program,
            &program.modules[module].model,
            &def.decorator_list[0].expression,
        )
        && runtime::binding(program, module, &def.decorator_list[0].expression) == Binding::Runtime
}

/// How many top-level functions and methods of top-level classes the marker
/// marks.
pub(crate) fn count(program: &Program) -> usize {
    program
        .modules
        .iter()
        .enumerate()
        .map(|(index, module)| {
            module
                .parsed
                .suite()
                .iter()
                .flat_map(|stmt| match stmt {
                    Stmt::FunctionDef(def) => vec![def],
                    Stmt::ClassDef(class) => class
                        .body
                        .iter()
                        .filter_map(|stmt| match stmt {
                            Stmt::FunctionDef(def) => Some(def),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                })
                .filter(|def| marked(program, index, def))
                .count()
        })
        .sum()
}

/// Each marker that decorates something other than a top-level function or
/// a method of a top-level class, the units that can run natively, that
/// shares a `def` with another decorator, or that an expression other than a
/// name or an attribute computes, as its module, its range and the
/// construct it makes. No build accepts one.
pub(crate) fn misplaced(program: &Program) -> Vec<(usize, TextRange, &'static str)> {
    let mut found = Vec::new();
    for (index, module) in program.modules.iter().enumerate() {
        let mut units = HashSet::new();
        for stmt in module.parsed.suite() {
            match stmt {
                Stmt::FunctionDef(def) => {
                    units.insert(ptr::from_ref(def));
                }
                Stmt::ClassDef(class) => {
                    units.extend(class.body.iter().filter_map(|stmt| match stmt {
                        Stmt::FunctionDef(def) => Some(ptr::from_ref(def)),
                        _ => None,
                    }));
                }
                _ => {}
            }
        }
        let mut finder = Misplaced {
            program,
            module: index,
            units: &units,
            found: Vec::new(),
        };
        finder.visit_body(module.parsed.suite());
        found.extend(
            finder
                .found
                .into_iter()
                .map(|(range, construct)| (index, range, construct)),
        );
    }
    found
}

/// Add an error to `report` for each misplaced marker of `program`.
pub(crate) fn report_misplaced(program: &Program, report: &mut Report) {
    for (module, range, construct) in misplaced(program) {
        report.add(
            program.modules[module].model.file(),
            range,
            "native-marker",
            Unsupported::new(construct, false).message(),
        );
    }
}

const COMPUTED: &str =
    "native marker that an expression other than a name or an attribute computes";

struct Misplaced<'a, 'db> {
    program: &'a Program<'db>,
    module: usize,
    units: &'a HashSet<*const StmtFunctionDef>,
    found: Vec<(TextRange, &'static str)>,
}

impl Misplaced<'_, '_> {
    // The range and binding of the marker among `decorators` that binds as
    // the program runs, if any does.
    fn marker(&self, decorators: &[Decorator]) -> Option<(TextRange, Binding)> {
        decorators.iter().find_map(|decorator| {
            let expr = &decorator.expression;
            if !marker(self.program, &self.program.modules[self.module].model, expr) {
                return None;
            }
            let binding = runtime::binding(self.program, self.module, expr);
            (binding != Binding::Absent).then(|| (decorator.range(), binding))
        })
    }
}

impl<'a> Visitor<'a> for Misplaced<'_, '_> {
    fn visit_stmt(&mut self, stmt: &'a Stmt) {
        match stmt {
            Stmt::FunctionDef(def) => {
                if let Some((range, binding)) = self.marker(&def.decorator_list) {
                    if binding == Binding::Computed {
                        self.found.push((range, COMPUTED));
                    } else if def.decorator_list.len() > 1 {
                        self.found
                            .push((range, "native marker with another decorator"));
                    } else if !self.units.contains(&ptr::from_ref(def)) {
                        let construct = "native marker on a function other than a top-level \
                                         function or a method of a top-level class";
                        self.found.push((range, construct));
                    }
                }
            }
            Stmt::ClassDef(class) => {
                if let Some((range, binding)) = self.marker(&class.decorator_list) {
                    let construct = if binding == Binding::Computed {
                        COMPUTED
                    } else {
                        "native marker on a class"
                    };
                    self.found.push((range, construct));
                }
            }
            _ => {}
        }
        visitor::walk_stmt(self, stmt);
    }
}

// Report whether any module of `program` imports the `ferropy` package as it
// runs.
fn imported(program: &Program) -> bool {
    program.modules.iter().any(|module| {
        program::runtime_imports(module.parsed.suite(), &module.dead)
            .into_iter()
            .any(|(stmt, _)| {
                let resolves = |name: Option<&str>, level| {
                    module
                        .model
                        .resolve_module(name, level)
                        .is_some_and(|resolved| {
                            resolved.file(module.model.db()) == Some(program.marker_stub)
                        })
                };
                match stmt {
                    Stmt::Import(import) => import
                        .names
                        .iter()
                        .any(|alias| resolves(Some(&alias.name), 0)),
                    Stmt::ImportFrom(import) => resolves(import.module.as_deref(), import.level),
                    _ => false,
                }
            })
    })
}

#[cfg(test)]
mod tests;
