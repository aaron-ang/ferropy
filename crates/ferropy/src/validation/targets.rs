//! Check assignment and deletion targets, and taint names whose value has a type error.

use ruff_python_ast::{Expr, ExprList, ExprTuple, visitor::Visitor};
use ruff_text_size::Ranged;

use super::{Validator, items};
use crate::{analysis::rebinding, rust_type::RustType, syntax::Unsupported};

impl<'a> Validator<'a, '_> {
    // A deleted name has no type to check, but the container and key of a
    // deleted item do. Calls bind the module's functions and imports
    // directly, and a type variable or alias has no value, so deleting their names
    // cannot unbind them.
    pub(super) fn visit_deletion(&mut self, target: &'a Expr) {
        match target {
            Expr::Name(name)
                if self.enclosing.is_empty()
                    && (self.functions.contains(name.id.as_str())
                        || self.imported.contains(name.id.as_str())
                        || self.type_name(&name.id)) =>
            {
                let construct = format!(
                    "deleting the function, import, type variable or type alias `{}`",
                    name.id
                );
                self.unsupported(name.range(), &Unsupported::new(construct, false));
            }
            Expr::Name(name) if rebinding::is_nonlocal(self.model, name) => {
                let construct = format!("deleting `{}`, which an outer function binds,", name.id);
                self.unsupported(name.range(), &Unsupported::new(construct, false));
            }
            Expr::Name(_) => {}
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                for element in elts {
                    self.visit_deletion(element);
                }
            }
            Expr::Attribute(attr) if self.object_attribute(attr, false) => {}
            Expr::Subscript(sub) => {
                self.check_union(&sub.value);
                self.visit_expr(&sub.value);
                match sub.slice.as_ref() {
                    Expr::Slice(slice) => {
                        for bound in [&slice.lower, &slice.upper, &slice.step]
                            .into_iter()
                            .flatten()
                        {
                            self.visit_expr(bound);
                        }
                    }
                    key => self.visit_expr(key),
                }
                self.check_item(target, sub, items::Access::Delete, None);
            }
            _ => self.visit_expr(target),
        }
    }

    // Visit an assignment target. Names assigned a value with a type error
    // repeat that error, so they are tainted instead of reported.
    pub(super) fn visit_target(&mut self, target: &'a Expr, value: Option<&Expr>) {
        self.taint_target(target, value);
        let stored = value.and_then(|value| self.operand_type(value));
        self.visit_stored(target, stored);
    }

    // Check the target of a `for` loop, which stores an element of `value`.
    // The element's type is not known here, so an item target gets no value
    // check.
    pub(super) fn visit_iterated_target(&mut self, target: &'a Expr, value: &Expr) {
        self.taint_target(target, Some(value));
        self.visit_stored(target, None);
    }

    pub(super) fn visit_stored(&mut self, target: &'a Expr, stored: Option<RustType>) {
        self.check_stored_items(target, stored);
        self.visit_expr(target);
    }

    // Check each item that an assignment to `target` stores. The types of the
    // elements that a tuple or list target unpacks are not known here.
    fn check_stored_items(&mut self, target: &Expr, stored: Option<RustType>) {
        match target {
            Expr::Subscript(sub) => {
                self.check_item(target, sub, items::Access::Set, stored);
            }
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                for elt in elts {
                    self.check_stored_items(elt, None);
                }
            }
            Expr::Starred(starred) => {
                self.check_stored_items(&starred.value, Some(RustType::List));
            }
            _ => {}
        }
    }

    fn taint_target(&mut self, target: &Expr, value: Option<&Expr>) {
        if value.is_some_and(|value| {
            self.type_error(value).is_some() || self.ty_errors.contains(&value.range())
        }) {
            self.taint(target);
        }
    }

    pub(super) fn taint(&mut self, target: &Expr) {
        match target {
            Expr::Name(name) => {
                self.tainted.insert(name.range);
            }
            Expr::Tuple(ExprTuple { elts, .. }) | Expr::List(ExprList { elts, .. }) => {
                for elt in elts {
                    self.taint(elt);
                }
            }
            Expr::Starred(starred) => self.taint(&starred.value),
            _ => {}
        }
    }

    // Report whether every binding that can supply this name was tainted.
    pub(super) fn tainted_global(&self, module: usize, name: &str) -> bool {
        self.program
            .module_definitions(module, name)
            .is_some_and(|reaching| {
                let definitions = reaching.definitions();
                !definitions.is_empty()
                    && definitions.iter().all(|definition| {
                        self.poisoned[module].contains(
                            &definition
                                .focus_range(self.model.db(), &self.program.modules[module].parsed)
                                .range(),
                        )
                    })
            })
    }

    pub(super) fn tainted_read(&self, expr: &Expr) -> bool {
        if let Expr::Attribute(attr) = expr
            && let Some(module) = self.program.module_of(self.module, &attr.value)
        {
            return self.tainted_global(module, &attr.attr);
        }
        let Expr::Name(name) = expr else {
            return false;
        };
        if name.ctx.is_store() {
            return self.tainted.contains(&name.range);
        }
        let db: &dyn ty_python_core::Db = self.model.db();
        self.model
            .reaching_definitions(name)
            .is_some_and(|reaching| {
                let definitions = reaching.definitions();
                !definitions.is_empty()
                    && definitions.iter().all(|definition| {
                        self.tainted
                            .contains(&definition.focus_range(db, self.parsed).range())
                    })
            })
    }
}
