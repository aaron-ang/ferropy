//! Check that the elements of sets hash.

use ruff_python_ast::{CmpOp, Expr, ExprCall};

use super::Validator;
use crate::{
    analysis::aliases::InferredType,
    rust_type::{self, RustType},
};

impl Validator<'_, '_> {
    // A set element must hash, and the runtime hashes only some types.
    pub(super) fn check_hashable(&mut self, expr: &Expr) {
        if !self.typed {
            return;
        }
        let kind = |validator: &Self, expr: &Expr| {
            expr.inferred_type(validator.model)
                .and_then(|ty| validator.rust_type(ty).ok())
        };
        let is_set =
            |validator: &Self, expr: &Expr| kind(validator, expr).is_some_and(RustType::is_set);
        let method = |call: &ExprCall, names: &[&str]| match call.func.as_ref() {
            Expr::Attribute(attr) => {
                names.contains(&attr.attr.as_str()) && is_set(self, &attr.value)
            }
            _ => false,
        };
        let checks: Vec<(&Expr, Member)> = match expr {
            Expr::Set(set) => set.elts.iter().map(|elt| (elt, Member::Element)).collect(),
            Expr::SetComp(comprehension) => vec![(&*comprehension.elt, Member::Element)],
            Expr::Compare(compare) => compare
                .ops
                .iter()
                .zip(compare.operands.windows(2))
                .filter(|(op, pair)| {
                    matches!(op, CmpOp::In | CmpOp::NotIn) && is_set(self, &pair[1])
                })
                .map(|(_, pair)| (&pair[0], Member::Needle))
                .collect(),
            Expr::Call(call) if method(call, &["add"]) => args(call, Member::Element),
            Expr::Call(call) if method(call, &["discard", "remove"]) => args(call, Member::Needle),
            _ => Vec::new(),
        };
        let db = self.model.db();
        for (value, role) in checks {
            let Some(ty) = value.inferred_type(self.model) else {
                continue;
            };
            if self.type_error(value).is_some() {
                continue;
            }
            let display = ty.display(db, &self.environment);
            let hashable = rust_type::hashable(db, &self.environment, self.class_scope(), ty);
            match role {
                // `CPython` looks up a set as the equal frozenset.
                Member::Needle if kind(self, value) == Some(RustType::Set) => {}
                Member::Element | Member::Needle if !hashable => {
                    let reason = format!("has type {display}, which is not provably hashable");
                    self.add(value, "unhashable-type", &reason);
                }
                Member::Element | Member::Needle => {}
            }
        }
    }
}

// What a set does with a value.
#[derive(Clone, Copy)]
enum Member {
    // Stores it.
    Element,
    // Looks it up.
    Needle,
}

fn args(call: &ExprCall, role: Member) -> Vec<(&Expr, Member)> {
    call.arguments.args.iter().map(|arg| (arg, role)).collect()
}
