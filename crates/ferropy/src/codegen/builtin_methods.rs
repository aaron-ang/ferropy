//! Methods of built-in types used as values, such as `xs.append`: calls of
//! them with evaluated arguments, and the functions that variables and
//! containers hold.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute};
use ruff_text_size::Ranged;

use super::expr::{self, Typed};
use super::operands::Operand;
use super::state::Kind;
use super::{Emitter, Unsupported, bytes, projection::Consumption, sets, strings, unpacking};
use crate::hir::ops::HirPythonVersion;
use crate::{
    hir::resolve::builtin_methods::{self as resolve_methods, ParameterKind, Taken},
    rust_type::{self, RustType},
};

impl Emitter<'_, '_> {
    /// Return the attribute that `function` is if it reads a method of a value
    /// of a built-in type.
    pub(super) fn builtin_method_read<'e>(&self, function: &'e Expr) -> Option<&'e ExprAttribute> {
        let attr = function.as_attribute_expr()?;
        let receiver = self.ty(attr.value.as_ref()).ok()?;
        rust_type::builtin_method(&self.model, receiver, attr).then_some(attr)
    }

    /// Call the method `name` of `receiver`, whose Python type is `python`,
    /// with arguments that are already evaluated, as a call of it does.
    pub(super) fn builtin_method(
        &mut self,
        node: &impl Ranged,
        receiver: Typed,
        python: &str,
        name: &str,
        args: Vec<Typed>,
        returns: RustType,
    ) -> Result<Typed> {
        let at = node.start();
        let args: Vec<_> = args
            .into_iter()
            .map(|arg| Operand::Value(arg, at))
            .collect();
        if bytes::method(receiver.1, name) {
            return self.bytes_method_of(node, receiver, python, name, args, Vec::new());
        }
        if strings::method(receiver.1, name) {
            return self.str_method_of(node, receiver, python, name, args, Vec::new());
        }
        if receiver.1.is_set() {
            return self.set_method_of(node, receiver, python, name, &args, returns);
        }
        // The caller converts the result to `returns`, checking an item's kind.
        self.method_of(
            node,
            &Operand::Value(receiver, at),
            python,
            name,
            &args,
            returns,
            Consumption::Tagged,
        )
    }

    /// Bind the receiver of the method that `attr` reads to a name of its own,
    /// so that calls use the object that the read found: the statement and the
    /// receiver.
    pub(super) fn held_receiver(&mut self, attr: &ExprAttribute) -> Result<(TokenStream, Typed)> {
        let (value, ty) = self.expr(&attr.value)?;
        let id = format_ident!("h{}", attr.start().to_u32());
        // A method of a number takes its receiver by value.
        let receiver = if ty.is_numeric() {
            quote!(#id.clone())
        } else {
            quote!(#id)
        };
        Ok((quote!(let #id = #value;), (receiver, ty)))
    }

    /// Make the method of a built-in type that `attr` reads a value, which
    /// holds its receiver and takes tagged arguments.
    pub(super) fn stored_builtin_method(&mut self, attr: &ExprAttribute) -> Result<Typed> {
        let name = attr.attr.as_str();
        let python = self.python_type(&attr.value);
        let unsupported = || {
            Unsupported::operation(
                attr,
                format!(
                    "method `{name}` of `{python}` as a value that a variable or a container holds"
                ),
            )
        };
        if sets::variadic(self.ty(attr.value.as_ref())?, name) {
            let (setup, receiver) = self.held_receiver(attr)?;
            let object = &receiver.0;
            let object = quote!(Value::from(#object.clone()));
            let result = expr::boxed(sets::from_sources(receiver, name, &quote!(&mut sources)));
            let code = quote!({
                #setup
                rt::Function::builtin_method(#name, #object, move |arguments| {
                    let arguments = rt::function::unnamed(#name, arguments)?;
                    let sources = arguments.positional().into_iter();
                    let sources = sources.map(|value| Source::from(rt::Iterable::object(value)));
                    let mut sources: Vec<_> = sources.collect();
                    Ok(#result)
                })
            });
            return Ok((code, RustType::Function));
        }
        let Taken { types, parameters } =
            resolve_methods::argument_types(&self.resolve(), attr).ok_or_else(unsupported)?;
        let (setup, (receiver, ty)) = self.held_receiver(attr)?;
        let mut arms = Vec::new();
        for types in types.values() {
            let ids: Vec<_> = (0..types.len())
                .map(|index| format_ident!("arg{index}"))
                .collect();
            let args = ids
                .iter()
                .zip(types)
                .map(|(id, &ty)| match ty {
                    // Such a parameter takes the truth of any object since 3.12.
                    RustType::Bool if self.python() < HirPythonVersion::PY312 => {
                        Ok((quote!(#id.switch()?), ty))
                    }
                    RustType::Bool => Ok((quote!(TryTruth::try_truth(#id)?), ty)),
                    _ => expr::checked(quote!(#id.clone()), ty),
                })
                .collect::<Result<_>>()?;
            let called = self.builtin_method(
                attr,
                (receiver.clone(), ty),
                &python,
                name,
                args,
                RustType::Value,
            );
            let result = match called {
                Ok(result) => expr::boxed(result),
                // A method that no call supports is rejected as a call of it is.
                Err(error) if arms.is_empty() => return Err(error),
                Err(error) if error.is::<Unsupported>() => return Err(unsupported()),
                Err(error) => return Err(error),
            };
            arms.push(quote!([#(#ids),*] => Ok(#result),));
        }
        let mut counts = types.keys();
        let least = counts.next();
        let most = counts.next_back().or(least);
        let (bindings, values) = if parameters
            .iter()
            .any(|one| one.kind == ParameterKind::Positional)
        {
            let given = parameters.iter().map(|_| false);
            let declared = parameters.iter().map(|one| {
                let kind = match one.kind {
                    ParameterKind::PositionalOnly => Kind::PositionalOnly,
                    ParameterKind::Positional => Kind::Positional,
                };
                unpacking::bound_parameter(&one.name, kind, one.default)
            });
            let bindings = quote! {
                let arguments = rt::function::collect(#name, arguments)?
                    .bind(#name, &[#(#declared),*], &[#(#given),*], 0)?
                    .leading();
            };
            (bindings, quote!(arguments.as_slice()))
        } else {
            let bindings = quote!(let arguments = rt::function::unnamed(#name, arguments)?;);
            (bindings, quote!(arguments.leading()))
        };
        let code = quote!({
            #setup
            let object = Value::from(#receiver.clone());
            rt::Function::builtin_method(#name, object, move |arguments| {
                #bindings
                match #values {
                    #(#arms)*
                    values => Err(rt::arguments::miscounted(#name, #least, #most, values.len())),
                }
            })
        });
        Ok((code, RustType::Function))
    }
}
