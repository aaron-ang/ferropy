//! Check the items of an object: `[]` calls the class's `__getitem__`, `[]=`
//! its `__setitem__`, and `del` its `__delitem__`. A slice of an object is
//! rejected, and so is a key or value that a method does not accept, or a
//! result that the expression does not have. A class without the method
//! raises `TypeError` at run time, so it is not rejected here.

use ruff_python_ast::{Expr, ExprSubscript};
use ruff_text_size::Ranged;

use super::{Validator, operators::Method};
use crate::{
    analysis::{dunder::Dunder, operators},
    rust_type::RustType,
    syntax::Unsupported,
};

// The item access that a subscript performs.
#[derive(Clone, Copy)]
pub(super) enum Access {
    Get,
    Set,
    Delete,
}

impl Access {
    fn dunder(self) -> Dunder {
        match self {
            Self::Get => Dunder::GetItem,
            Self::Set => Dunder::SetItem,
            Self::Delete => Dunder::DelItem,
        }
    }

    fn slice(self) -> &'static str {
        match self {
            Self::Get => "slicing an object",
            Self::Set => "assigning to a slice of an object",
            Self::Delete => "deleting a slice of an object",
        }
    }

    fn syntax(self) -> &'static str {
        match self {
            Self::Get => "`[]`",
            Self::Set => "`[]=`",
            Self::Delete => "`del`",
        }
    }
}

impl Validator<'_, '_> {
    // Check the read of an item, the only subscript that is a load.
    pub(super) fn check_load_item(&mut self, expr: &Expr) {
        if let Expr::Subscript(sub) = expr
            && sub.ctx.is_load()
        {
            self.check_item(expr, sub, Access::Get, None);
        }
    }

    // Reject the union types whose items the emitter cannot tell apart: a slice
    // of one, and one with members that ty does not list.
    pub(super) fn check_container(&mut self, sub: &ExprSubscript) {
        let classes = self.searched_classes(&sub.value);
        // `check_item` reports the slice of an object.
        if classes.is_none_or(|classes| sub.slice.is_slice_expr() && classes.is_empty()) {
            self.check_union(&sub.value);
        }
    }

    // Check one item access of `expr`, which subscripts `sub`. `value` is the
    // type of the value that the access stores. Report whether it reported.
    pub(super) fn check_item(
        &mut self,
        expr: &Expr,
        sub: &ExprSubscript,
        access: Access,
        value: Option<RustType>,
    ) -> bool {
        let classes = self.searched_classes(&sub.value).unwrap_or_default();
        if classes.is_empty() {
            return false;
        }
        if sub.slice.is_slice_expr() {
            self.unsupported(sub.range(), &Unsupported::new(access.slice(), false));
            return true;
        }
        let key = self.operand_type(&sub.slice);
        let result = self.operand_type(expr);
        let error = classes
            .into_iter()
            .find_map(|class| self.item_error(class, access, key, value, result));
        match error {
            Some(construct) => {
                self.unsupported(expr.range(), &Unsupported::new(construct, false));
                true
            }
            None => false,
        }
    }

    // The construct that keeps the emitter from calling the item method on an
    // object of `class`, or `None` when every class that the object can be
    // takes the key and value, and returns a value that fits the result.
    fn item_error(
        &self,
        class: usize,
        access: Access,
        key: Option<RustType>,
        value: Option<RustType>,
        result: Option<RustType>,
    ) -> Option<String> {
        let dunder = access.dunder();
        let general = self.special_method(class, dunder);
        for concrete in self.program.classes.family(class) {
            let Some((owner, def)) = self.classes.defined(concrete, dunder) else {
                continue;
            };
            let name = self.classes.entries[concrete].statement.name.as_str();
            let method = Method {
                owner,
                def,
                concrete,
            };
            let arguments = [(1, key), (2, value)];
            for (index, arg) in arguments {
                let Some(ty) = arg else { continue };
                if general.is_some_and(|general| self.takes_anything(general, index)) {
                    continue;
                }
                let declared = self.parameter_type(method, index);
                let fits =
                    |other: RustType| declared.is_none_or(|param| operators::accepts(param, other));
                for other in self.concrete(ty) {
                    let other = other.map_or(ty, |class| self.program.classes.exact(class));
                    if !fits(other) {
                        return Some(format!(
                            "{syntax} that can call `{name}.{method}` with a type that it does not accept",
                            syntax = access.syntax(),
                            method = dunder,
                        ));
                    }
                }
            }
            if let (Access::Get, Some(result)) = (access, result)
                && let Some(returned) = self.return_type(method)
                && !operators::accepts(result, returned)
                && !general.is_some_and(|general| self.returns_anything(general))
            {
                return Some(format!(
                    "{syntax} that can call `{name}.{method}` and get a type that the expression does not have",
                    syntax = access.syntax(),
                    method = dunder,
                ));
            }
        }
        None
    }
}
