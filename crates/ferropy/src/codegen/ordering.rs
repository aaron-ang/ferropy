//! The builtins and methods that order values, which the runtime's `order`
//! module runs.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute, ExprCall};
use ruff_text_size::Ranged;
use ty_python_semantic::types::{KnownClass, ProgramEnvironment, Type};
use ty_python_semantic::{Db, HasType};

use super::expr::{self, Typed};
use super::{Emitter, Unsupported};
use crate::rust_type::{self, RustType};

// Report whether the values of a type have a total order, so that comparing
// them never raises and any comparison sequence gives `CPython`'s result.
// `Never` has no values to compare, as in an empty tuple.
// Tuples stay out until ty exposes their element types, since a tuple of
// `int` and `Any` is assignable to `tuple[int, ...]` like one of `int` only.
fn totally_ordered<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> bool {
    !rust_type::contains_dynamic(db, ty)
        && [KnownClass::Int, KnownClass::Str]
            .into_iter()
            .any(|class| ty.is_assignable_to(db, environment, class.to_instance(db, environment)))
}

// The type of the elements of a list or tuple.
fn element<'db>(
    db: &'db dyn Db,
    environment: &ProgramEnvironment<'db>,
    ty: Type<'db>,
) -> Option<Type<'db>> {
    [KnownClass::List, KnownClass::Tuple]
        .into_iter()
        .find_map(|class| ty.known_specialization(db, environment, class))
        .and_then(|specialization| specialization.types(db).first().copied())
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
        let mut default = None;
        for keyword in &call.arguments.keywords {
            match keyword.arg.as_deref() {
                Some("default") => default = Some(&keyword.value),
                _ => bail!("{}: keyword arguments", self.location(keyword.start())),
            }
        }
        let function = format_ident!("{name}");
        let code = match call.arguments.args.as_ref() {
            [iterable] => {
                let values = self.ordered_iterable(call, iterable, name)?;
                if let Some(default) = default {
                    let default = self.boxed(default)?;
                    let function = format_ident!("{name}_or");
                    quote!(rt::order::#function(#values, #default))
                } else {
                    quote!(rt::order::#function(#values, PYTHON)?)
                }
            }
            [_, _, ..] if default.is_none() => {
                self.check_ordered(call, call.inferred_type(&self.model), name)?;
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

    // Emit `sorted` over a list or tuple.
    pub(super) fn sorted(&mut self, call: &ExprCall) -> Result<Typed> {
        let [iterable] = call.arguments.args.as_ref() else {
            bail!("{}: invalid `sorted` call", self.location(call.start()))
        };
        let values = self.ordered_iterable(call, iterable, "sorted")?;
        let reverse = self.reverse(call)?;
        Ok((quote!(rt::order::sorted(#values, #reverse)), RustType::List))
    }

    // Emit `list.sort` on the list that `attr` names.
    pub(super) fn sort(&mut self, call: &ExprCall, attr: &ExprAttribute) -> Result<Typed> {
        if !call.arguments.args.is_empty() {
            bail!("{}: invalid `list.sort` call", self.location(call.start()));
        }
        let db = self.model.db();
        let environment = self.model.program_environment();
        let ty = attr
            .value
            .inferred_type(&self.model)
            .and_then(|ty| element(db, &environment, ty));
        self.check_ordered(call, ty, "list.sort")?;
        let (list, _) = self.borrowed(&attr.value)?;
        let reverse = self.reverse(call)?;
        Ok((quote!(#list.sort(#reverse)), RustType::None))
    }

    // Emit a list or tuple whose elements have a total order.
    fn ordered_iterable(
        &mut self,
        call: &ExprCall,
        iterable: &Expr,
        name: &str,
    ) -> Result<TokenStream> {
        let (values, ty) = self.expr(iterable)?;
        if !matches!(ty, RustType::List | RustType::Tuple) {
            return Err(Unsupported::error(
                iterable,
                "unsupported-operation",
                format!("`{name}` over `{}`", self.python_type(iterable)),
                true,
            ));
        }
        let db = self.model.db();
        let environment = self.model.program_environment();
        let ty = iterable
            .inferred_type(&self.model)
            .and_then(|ty| element(db, &environment, ty));
        self.check_ordered(call, ty, name)?;
        Ok(values)
    }

    // Report values whose order is not total.
    fn check_ordered(&self, call: &ExprCall, ty: Option<Type<'_>>, name: &str) -> Result<()> {
        let db = self.model.db();
        let environment = self.model.program_environment();
        if ty.is_some_and(|ty| totally_ordered(db, &environment, ty)) {
            return Ok(());
        }
        let shown = ty.map_or_else(
            || "unknown".to_owned(),
            |ty| ty.display(db, &environment).to_string(),
        );
        let tuple = ty.is_some_and(|ty| {
            let object = KnownClass::Object.to_instance(db, &environment);
            ty.is_assignable_to(
                db,
                &environment,
                Type::homogeneous_tuple(db, &environment, object),
            )
        });
        Err(Unsupported::error(
            call,
            "unsupported-operation",
            format!("ordering `{shown}` values with `{name}`"),
            tuple,
        ))
    }

    // Emit the `reverse` keyword argument, which defaults to `False`.
    fn reverse(&mut self, call: &ExprCall) -> Result<TokenStream> {
        let mut reverse = quote!(false);
        for keyword in &call.arguments.keywords {
            match keyword.arg.as_deref() {
                Some("reverse") => reverse = self.expected(&keyword.value, RustType::Bool)?,
                _ => bail!("{}: keyword arguments", self.location(keyword.start())),
            }
        }
        Ok(reverse)
    }
}
