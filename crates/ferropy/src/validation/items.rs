//! Check the items of an object: `[]` calls the class's `__getitem__`, `[]=`
//! its `__setitem__`, and `del` its `__delitem__`. A slice of an object is
//! rejected, and so is a key or value that a method does not accept, or a
//! result that the expression does not have. A class without the method
//! raises `TypeError` at run time, so it is not rejected here.

use ruff_python_ast::{Expr, ExprSubscript};
use ruff_text_size::Ranged;

use super::Validator;
use crate::{
    analysis::{aliases::InferredType, dunder::Dunder, operators},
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

    // Check one item access of `expr`, which subscripts `sub`. `value` is the
    // type of the value that the access stores. Report whether it reported.
    pub(super) fn check_item(
        &mut self,
        expr: &Expr,
        sub: &ExprSubscript,
        access: Access,
        value: Option<RustType>,
    ) -> bool {
        let Some(RustType::Object(class)) = self.operand_type(&sub.value) else {
            return false;
        };
        if sub.slice.is_slice_expr() {
            self.unsupported(sub.range(), &Unsupported::new(access.slice(), false));
            return true;
        }
        let key = self.operand_type(&sub.slice);
        let result = self.operand_type(expr);
        let error = self.item_error(class.index, access, key, value, result);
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
        for concrete in self.program.classes.family(class) {
            let Some((owner, def)) = self.classes.defined(concrete, dunder) else {
                continue;
            };
            let name = self.classes.entries[concrete].statement.name.as_str();
            let module = &self.program.modules[self.classes.entries[owner].module].model;
            let parameter = |index: usize| {
                def.parameters
                    .iter_non_variadic_params()
                    .nth(index)
                    .and_then(|parameter| parameter.annotation())
                    .and_then(|annotation| annotation.inferred_type(module))
                    .and_then(|ty| self.type_for(concrete, ty).ok())
            };
            let arguments = [(1, key), (2, value)];
            for (index, arg) in arguments {
                let Some(ty) = arg else { continue };
                let declared = parameter(index);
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
                && let Some(returned) = def
                    .returns
                    .as_deref()
                    .and_then(|annotation| annotation.inferred_type(module))
                    .and_then(|ty| self.type_for(concrete, ty).ok())
                && result.join(returned) != result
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
