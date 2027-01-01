//! Reject recursive type aliases whose type arguments grow.
//!
//! `type N[T] = int | list[N[list[T]]]` names infinitely many types, because
//! each use of `N` leads to another one. Code that follows such an alias never
//! ends, so this check reads only the code that names aliases.

use std::{
    collections::{HashMap, HashSet},
    slice,
};

use ruff_db::parsed;
use ruff_python_ast::{
    Expr, ExprSubscript, Stmt, TypeParams,
    visitor::{self, Visitor},
};
use ruff_text_size::{Ranged, TextRange};
use ty_python_core::definition::{Definition, DefinitionKind};
use ty_python_semantic::{Db, SemanticModel, types::Type};

use crate::{
    analysis::{
        self,
        aliases::{self, InferredType},
        classes,
    },
    diagnostics::Report,
    program::Program,
    syntax::Unsupported,
};

/// Report each use of an alias that a recursive alias gives larger type
/// arguments than its own, and return whether there is any. An argument that
/// holds a type parameter inside a larger type counts, even in the rare case
/// that the types stay finite.
pub(super) fn check(program: &Program, report: &mut Report) -> bool {
    let mut pending = Vec::new();
    for module in &program.modules {
        let mut uses = Uses::new(&module.model);
        uses.visit_body(module.parsed.suite());
        pending.extend(uses.found.into_iter().map(|used| used.alias));
    }
    let Some(module) = program.modules.first() else {
        return false;
    };
    let db = module.model.db();
    let mut aliases = HashMap::new();
    while let Some(alias) = pending.pop() {
        aliases.entry(alias).or_insert_with(|| {
            let uses = uses_in(db, alias);
            pending.extend(uses.iter().map(|used| used.alias));
            uses
        });
    }
    let mut found = false;
    for (&alias, uses) in &aliases {
        for used in uses {
            if used.grows && reaches(&aliases, used.alias, alias) {
                let name = alias.name(db).unwrap_or_default();
                let construct = format!("recursive type alias `{name}` whose type arguments grow");
                report.add(
                    alias.file(db),
                    used.range,
                    "unsupported-type",
                    Unsupported::new(construct, false).message(),
                );
                found = true;
            }
        }
    }
    found
}

// Report whether following the alias `from` leads to `to`.
fn reaches<'db>(
    aliases: &HashMap<Definition<'db>, Vec<Use<'db>>>,
    from: Definition<'db>,
    to: Definition<'db>,
) -> bool {
    let mut seen = HashSet::new();
    let mut pending = vec![from];
    while let Some(alias) = pending.pop() {
        if alias == to {
            return true;
        }
        if seen.insert(alias) {
            pending.extend(aliases[&alias].iter().map(|used| used.alias));
        }
    }
    false
}

// The aliases that the value of `alias` and the defaults of its type parameters
// name.
fn uses_in<'db>(db: &'db dyn Db, alias: Definition<'db>) -> Vec<Use<'db>> {
    let model = SemanticModel::new(db, alias.program_file(db));
    let parsed = parsed::parsed_module(db, alias.python_file(db)).load(db);
    let mut uses = Uses::new(&model);
    match alias.kind(db) {
        DefinitionKind::TypeAlias(statement) => {
            let statement = statement.node(&parsed);
            for parameter in statement
                .type_params
                .iter()
                .flat_map(|params| &params.type_params)
            {
                if let Some(default) = parameter.default() {
                    uses.visit_expr(default);
                }
            }
            uses.visit_expr(&statement.value);
        }
        DefinitionKind::Assignment(assignment) => uses.visit_expr(assignment.value(&parsed)),
        _ => {}
    }
    uses.found
}

struct Use<'db> {
    alias: Definition<'db>,
    range: TextRange,
    // Whether a type argument holds a type parameter inside a larger type.
    grows: bool,
}

// Collect the aliases that code names, also inside quotes.
struct Uses<'m, 'db> {
    model: &'m SemanticModel<'db>,
    found: Vec<Use<'db>>,
}

impl<'m, 'db> Uses<'m, 'db> {
    fn new(model: &'m SemanticModel<'db>) -> Self {
        Self {
            model,
            found: Vec::new(),
        }
    }

    fn add(&mut self, expr: &Expr, range: TextRange, arguments: &[Expr]) {
        if let Some(alias) = aliases::named(self.model, expr) {
            let grows = grows_unseen(self.model.db(), alias)
                || arguments.iter().any(|argument| {
                    !names_parameter(self.model, argument)
                        && classes::names_type_variable(self.model, argument)
                });
            self.found.push(Use {
                alias,
                range,
                grows,
            });
        }
    }
}

impl Visitor<'_> for Uses<'_, '_> {
    fn visit_stmt(&mut self, stmt: &Stmt) {
        if !analysis::unreachable(self.model, stmt.range()) {
            visitor::walk_stmt(self, stmt);
        }
    }

    fn visit_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::StringLiteral(text) => {
                if let Some((quoted, model)) = self.model.enter_string_annotation(text) {
                    let mut uses = Uses::new(&model);
                    uses.visit_expr(quoted.expr());
                    self.found.extend(uses.found);
                }
            }
            Expr::Subscript(ExprSubscript {
                value,
                slice: index,
                ..
            }) => {
                let arguments = match index.as_ref() {
                    Expr::Tuple(tuple) => tuple.elts.as_slice(),
                    argument => slice::from_ref(argument),
                };
                self.add(value, expr.range(), arguments);
                if let Expr::Attribute(attr) = value.as_ref() {
                    self.visit_expr(&attr.value);
                } else if !value.is_name_expr() {
                    self.visit_expr(value);
                }
                self.visit_expr(index);
            }
            Expr::Name(_) | Expr::Attribute(_) => {
                self.add(expr, expr.range(), &[]);
                visitor::walk_expr(self, expr);
            }
            _ => visitor::walk_expr(self, expr),
        }
    }
}

// Report whether `argument` is only the name of a type parameter, also inside
// quotes.
fn names_parameter(model: &SemanticModel, argument: &Expr) -> bool {
    if let Expr::StringLiteral(text) = argument {
        return model
            .enter_string_annotation(text)
            .is_some_and(|(quoted, model)| names_parameter(&model, quoted.expr()));
    }
    argument.is_name_expr() && matches!(argument.inferred_type(model), Some(Type::TypeVar(_)))
}

// Report whether a use of `alias` can grow without a larger argument: through
// a default that names another type parameter, or a parameter that stands for
// several types.
fn grows_unseen<'db>(db: &'db dyn Db, alias: Definition<'db>) -> bool {
    let DefinitionKind::TypeAlias(statement) = alias.kind(db) else {
        return false;
    };
    let model = SemanticModel::new(db, alias.program_file(db));
    let parsed = parsed::parsed_module(db, alias.python_file(db)).load(db);
    let parameters = statement.node(&parsed).type_params.as_deref();
    parameters.is_some_and(|TypeParams { type_params, .. }| {
        type_params.iter().any(|parameter| {
            !parameter.is_type_var()
                || parameter
                    .default()
                    .is_some_and(|default| classes::names_type_variable(&model, default))
        })
    })
}
