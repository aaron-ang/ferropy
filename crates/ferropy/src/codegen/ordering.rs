//! The builtins that order values, which the runtime's `order` module runs.

use anyhow::{Result, bail};
use quote::{format_ident, quote};
use ruff_python_ast::ExprCall;
use ruff_text_size::Ranged;
use ty_python_semantic::types::{KnownClass, ProgramEnvironment, Type};
use ty_python_semantic::{Db, HasType};

use super::expr::{self, Typed};
use super::{Emitter, Unsupported};
use crate::rust_type::{self, RustType};

// Report whether the values of a type have a total order, so that comparing
// them never raises and any comparison sequence gives `CPython`'s result.
// Tuples stay out until ty exposes their element types, since a tuple of
// `int` and `Any` is assignable to `tuple[int, ...]` like one of `int` only.
fn totally_ordered<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    !rust_type::contains_dynamic(db, ty)
        && !matches!(ty, Type::Never)
        && [KnownClass::Int, KnownClass::Str]
            .into_iter()
            .any(|class| ty.is_assignable_to(db, environment, class.to_instance(db, environment)))
}

impl Emitter<'_, '_> {
    // Emit `min` or `max` over one iterable, with an optional default, or
    // over two or more arguments.
    pub(super) fn extreme(
        &mut self,
        call: &ExprCall,
        name: &str,
        inferred: RustType,
    ) -> Result<Typed> {
        let db = self.model.db();
        let environment = self.model.program_environment();
        let mut default = None;
        for keyword in &call.arguments.keywords {
            match keyword.arg.as_deref() {
                Some("default") => default = Some(&keyword.value),
                _ => bail!("{}: keyword arguments", self.location(keyword.start())),
            }
        }
        if let Some(default) = default
            && let Some(ty) = default.inferred_type(&self.model)
            && Type::none(db, &environment).is_assignable_to(db, &environment, ty)
        {
            // The result type then cannot tell `None` elements from the
            // default.
            return Err(Unsupported::error(
                default,
                "unsupported-operation",
                format!("`{name}` with a default that can be `None`"),
                true,
            ));
        }
        let result = call.inferred_type(&self.model);
        if !result.is_some_and(|ty| totally_ordered(db, &environment, ty)) {
            let shown = result.map_or_else(
                || "unknown".to_owned(),
                |ty| ty.display(db, &environment).to_string(),
            );
            let tuple = result.is_some_and(|ty| {
                let object = KnownClass::Object.to_instance(db, &environment);
                ty.is_assignable_to(
                    db,
                    &environment,
                    Type::homogeneous_tuple(db, &environment, object),
                )
            });
            return Err(Unsupported::error(
                call,
                "unsupported-operation",
                format!("ordering `{shown}` values with `{name}`"),
                tuple,
            ));
        }
        let function = format_ident!("{name}");
        let code = match call.arguments.args.as_ref() {
            [iterable] => {
                let (values, ty) = self.expr(iterable)?;
                if !matches!(ty, RustType::List | RustType::Tuple) {
                    return Err(Unsupported::error(
                        iterable,
                        "unsupported-operation",
                        format!("`{name}` over `{}`", self.python_type(iterable)),
                        true,
                    ));
                }
                if let Some(default) = default {
                    let default = self.boxed(default)?;
                    let function = format_ident!("{name}_or");
                    quote!(rt::order::#function(#values, #default))
                } else {
                    quote!(rt::order::#function(#values, PYTHON)?)
                }
            }
            [_, _, ..] if default.is_none() => {
                let mut values = Vec::new();
                for arg in &call.arguments.args {
                    values.push(self.boxed(arg)?);
                }
                quote!(rt::order::#function([#(#values),*], PYTHON)?)
            }
            _ => bail!("{}: invalid `{name}` call", self.location(call.start())),
        };
        Ok(expr::unbox(code, inferred))
    }
}
