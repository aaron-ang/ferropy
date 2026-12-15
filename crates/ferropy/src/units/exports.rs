//! Find the names a module's `*` import binds.

use std::collections::HashSet;

use ruff_python_ast::{
    Expr, Operator, Stmt,
    visitor::{self, Visitor},
};

/// The names a module's `*` import binds.
pub(super) enum Exports {
    /// Names without a leading underscore, when the module has no `__all__`.
    Public,
    /// The names a literal `__all__` lists.
    Listed(HashSet<String>),
    /// Any name, when `__all__` changes in a way this does not follow.
    Unknown,
}

impl Exports {
    /// The names that `from m import *` binds, for `m`'s statements.
    pub(super) fn of(suite: &[Stmt]) -> Self {
        struct Mentions(bool);
        impl<'a> Visitor<'a> for Mentions {
            fn visit_expr(&mut self, expr: &'a Expr) {
                if let Expr::Name(name) = expr
                    && name.id.as_str() == "__all__"
                {
                    self.0 = true;
                }
                visitor::walk_expr(self, expr);
            }
        }
        let mut exports = Self::Public;
        for stmt in suite {
            let (target, value, extend) = match stmt {
                Stmt::Assign(assign) if assign.targets.len() == 1 => {
                    (&assign.targets[0], Some(&*assign.value), false)
                }
                Stmt::AnnAssign(assign) => (&*assign.target, assign.value.as_deref(), false),
                Stmt::AugAssign(assign) if assign.op == Operator::Add => {
                    (&*assign.target, Some(&*assign.value), true)
                }
                _ => {
                    let mut mentions = Mentions(false);
                    mentions.visit_stmt(stmt);
                    if mentions.0 {
                        return Self::Unknown;
                    }
                    continue;
                }
            };
            let mut mentions = Mentions(false);
            mentions.visit_stmt(stmt);
            if !mentions.0 {
                continue;
            }
            let names = value.and_then(literal_names);
            exports = match (target, names, exports) {
                (Expr::Name(name), Some(names), exports) if name.id.as_str() == "__all__" => {
                    match (extend, exports) {
                        (false, _) => Self::Listed(names),
                        (true, Self::Listed(mut listed)) => {
                            listed.extend(names);
                            Self::Listed(listed)
                        }
                        (true, _) => return Self::Unknown,
                    }
                }
                _ => return Self::Unknown,
            };
        }
        exports
    }

    /// Whether `from m import *` binds `name`.
    pub(super) fn contains(&self, name: &str) -> bool {
        match self {
            Self::Public => !name.starts_with('_'),
            Self::Listed(names) => names.contains(name),
            Self::Unknown => true,
        }
    }
}

// The strings of a list or tuple of string literals.
fn literal_names(expr: &Expr) -> Option<HashSet<String>> {
    let elements = match expr {
        Expr::List(list) => &list.elts,
        Expr::Tuple(tuple) => &tuple.elts,
        _ => return None,
    };
    elements
        .iter()
        .map(|element| match element {
            Expr::StringLiteral(string) => Some(string.value.to_str().to_owned()),
            _ => None,
        })
        .collect()
}
