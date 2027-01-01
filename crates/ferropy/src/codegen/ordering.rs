//! The builtins and methods that order values, which the runtime's `order`
//! module runs.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute, ExprCall};
use ruff_text_size::Ranged;

use super::expr::{self, Typed};
use super::{Emitter, Unsupported};
use crate::hir::{
    ops::HirCmpOp,
    resolve::ordering::{self, OrderItems, OrderRejection},
};
use crate::rust_type::RustType;

// The keyword arguments of an ordering call. A `key` of `None` is no key.
#[derive(Default)]
struct Keywords<'a> {
    default: Option<&'a Expr>,
    reverse: Option<&'a Expr>,
    key: Option<&'a Expr>,
    // Whether `key` comes before the other keyword, which Python evaluates
    // in that order.
    key_first: bool,
}

impl Keywords<'_> {
    // Order `other`, which evaluates the other keyword, and the statements
    // that run where the key is, as they appear in the call.
    fn ordered(&self, setup: &TokenStream, other: &TokenStream) -> TokenStream {
        if self.key_first {
            quote!(#setup #other)
        } else {
            quote!(#other #setup)
        }
    }
}

fn reject(rejection: OrderRejection) -> anyhow::Error {
    match rejection {
        OrderRejection::Operation { range, construct } => Unsupported::operation(&range, construct),
        OrderRejection::Planned { range, construct } => Unsupported::planned(&range, construct),
    }
}

impl<'db> Emitter<'_, 'db> {
    // Report a comparison of two lists or tuples that hold objects whose
    // methods may not accept each other.
    pub(super) fn check_ordered_pair(&self, op: HirCmpOp, left: &Expr, right: &Expr) -> Result<()> {
        ordering::check_ordered_pair(&self.resolve(), op, left, right).map_err(reject)
    }

    // Report the field that `annotation` declares if it holds objects whose
    // methods may not accept each other.
    pub(super) fn check_ordered_field(&self, op: HirCmpOp, annotation: &Expr) -> Result<()> {
        ordering::check_ordered_field(&self.resolve(), op, annotation).map_err(reject)
    }

    // Emit `min` or `max` over one iterable, with an optional default, or
    // over two or more arguments.
    pub(super) fn extreme(
        &mut self,
        call: &ExprCall,
        name: &str,
        inferred: RustType,
    ) -> Result<Typed> {
        let keywords = self.keywords(call, &["default", "key"])?;
        let suffix = if keywords.key.is_some() { "_by" } else { "" };
        let function = format_ident!("{name}{suffix}");
        let code = match call.arguments.args.as_ref() {
            [iterable] => {
                let keyed = keywords.key.is_some();
                let (iterable, values, items) =
                    self.ordered_iterable(call, iterable, name, keyed)?;
                let (setup, key) = self.key(call, keywords.key, name, &items)?;
                let arguments = key.into_iter().collect::<Vec<_>>();
                // CPython evaluates the default before it iterates.
                if let Some(default) = keywords.default {
                    let default = self.boxed(default)?;
                    let function = format_ident!("{name}{suffix}_or");
                    let statements = keywords.ordered(&setup, &quote!(let default = #default;));
                    quote!({
                        let values = #iterable;
                        #statements
                        rt::order::#function(#values, #(#arguments,)* default)?
                    })
                } else {
                    quote!({
                        let values = #iterable;
                        #setup
                        rt::order::#function(#values, #(#arguments),*)?
                    })
                }
            }
            [_, _, ..] if keywords.default.is_none() => {
                let items = OrderItems::from_exprs(&self.resolve(), &call.arguments.args);
                let (setup, key) = self.key(call, keywords.key, name, &items)?;
                if key.is_none() {
                    let result = OrderItems::from_call_result(&self.resolve(), call);
                    result
                        .check_ordered(&self.resolve(), call, name, &call.arguments.args[0])
                        .map_err(reject)?;
                }
                let mut values = Vec::new();
                for arg in &call.arguments.args {
                    values.push(self.boxed(arg)?);
                }
                let values = quote!([#(#values),*].map(Ok));
                let arguments = key.into_iter().collect::<Vec<_>>();
                if setup.is_empty() {
                    quote!(rt::order::#function(#values, #(#arguments),*)?)
                } else {
                    quote!({
                        let values = #values;
                        #setup
                        rt::order::#function(values, #(#arguments),*)?
                    })
                }
            }
            _ => bail!("{}: invalid `{name}` call", self.location(call.start())),
        };
        expr::unbox(code, inferred)
    }

    // Emit `sorted` over one iterable.
    pub(super) fn sorted(&mut self, call: &ExprCall) -> Result<Typed> {
        let [iterable] = call.arguments.args.as_ref() else {
            bail!("{}: invalid `sorted` call", self.location(call.start()))
        };
        let keywords = self.keywords(call, &["reverse", "key"])?;
        let keyed = keywords.key.is_some();
        let (iterable, values, items) = self.ordered_iterable(call, iterable, "sorted", keyed)?;
        let (setup, key) = self.key(call, keywords.key, "sorted", &items)?;
        let reverse = self.reverse(keywords.reverse)?;
        let statements = keywords.ordered(&setup, &quote!(let reverse = #reverse;));
        let sorted = if let Some(key) = key {
            quote!(rt::order::sorted_by(#values, reverse, #key)?)
        } else {
            quote!(rt::order::sorted(#values, reverse)?)
        };
        Ok((
            quote!({
                let values = #iterable;
                #statements
                #sorted
            }),
            RustType::List,
        ))
    }

    // Emit `list.sort` on the list that `attr` names.
    pub(super) fn sort(&mut self, call: &ExprCall, attr: &ExprAttribute) -> Result<Typed> {
        if !call.arguments.args.is_empty() {
            bail!("{}: invalid `list.sort` call", self.location(call.start()));
        }
        let keywords = self.keywords(call, &["reverse", "key"])?;
        let items = OrderItems::from_list_expr(&self.resolve(), &attr.value);
        let (setup, key) = self.key(call, keywords.key, "list.sort", &items)?;
        if key.is_none() {
            items
                .check_ordered(&self.resolve(), call, "list.sort", &attr.value)
                .map_err(reject)?;
        }
        let (list, _) = self.borrowed(&attr.value)?;
        let reverse = self.reverse(keywords.reverse)?;
        let sort = match key {
            Some(key) if !setup.is_empty() => {
                let statements = keywords.ordered(&setup, &quote!(let reverse = #reverse;));
                quote!({
                    let list = &#list;
                    #statements
                    list.sort_by(reverse, #key)?
                })
            }
            Some(key) => quote!(#list.sort_by(#reverse, #key)?),
            None => quote!(#list.sort(#reverse)?),
        };
        Ok((sort, RustType::None))
    }

    // Emit an iterable of orderable values, and the pass over it once `values`
    // holds it. Return the types of its values too, where ty exposes them.
    fn ordered_iterable(
        &mut self,
        call: &ExprCall,
        iterable: &Expr,
        name: &str,
        keyed: bool,
    ) -> Result<(TokenStream, TokenStream, OrderItems<'db>)> {
        let iterated = self.iterated(iterable)?;
        let types =
            OrderItems::from_iterable(&self.resolve(), call, iterable, name, keyed, iterated.kind);
        let place = iterated.kind.handle(&format_ident!("values"));
        let Some(pass) = self.pass(iterated.kind, place)? else {
            return Err(Unsupported::planned(
                iterable,
                format!("`{name}` over `{}`", self.python_type(iterable)),
            ));
        };
        if !keyed {
            types
                .check_ordered(&self.resolve(), call, name, iterable)
                .map_err(reject)?;
        }
        let types = types.without_dict_items(iterated.kind);
        Ok((iterated.held(), pass.values(), types))
    }

    // Emit the `reverse` keyword argument, which defaults to `False`.
    fn reverse(&mut self, reverse: Option<&Expr>) -> Result<TokenStream> {
        reverse.map_or_else(
            || Ok(quote!(false)),
            |reverse| self.expected(reverse, RustType::Bool),
        )
    }

    // Read the keyword arguments of an ordering call, which the gate limits
    // to `accepted`.
    fn keywords<'c>(&self, call: &'c ExprCall, accepted: &[&str]) -> Result<Keywords<'c>> {
        let mut keywords = Keywords::default();
        for keyword in &call.arguments.keywords {
            let name = keyword
                .arg
                .as_deref()
                .filter(|name| accepted.contains(name));
            match (name, &keyword.value) {
                (Some("default"), value) => keywords.default = Some(value),
                (Some("reverse"), value) => keywords.reverse = Some(value),
                (Some("key"), Expr::NoneLiteral(_)) => {}
                (Some("key"), value) => {
                    keywords.key = Some(value);
                    keywords.key_first = keywords.default.is_none() && keywords.reverse.is_none();
                }
                _ => bail!("{}: keyword arguments", self.location(keyword.start())),
            }
        }
        Ok(keywords)
    }

    // Emit a `key` function as a closure from a value to its key, which
    // must be orderable, after the statements that run where the key
    // is. `items` are the types of the values, where ty exposes them.
    fn key(
        &mut self,
        call: &ExprCall,
        key: Option<&Expr>,
        name: &str,
        items: &OrderItems<'db>,
    ) -> Result<(TokenStream, Option<TokenStream>)> {
        let Some(key) = key else {
            return Ok((TokenStream::new(), None));
        };
        let item = items.joined_rust_type(&self.resolve());
        if let Some(function) = self.ordering_function(key) {
            let value = &[quote!(item.clone())];
            let value = expr::boxed(self.ordering_value(key, function, value, items)?);
            let closure = quote!(|item: &Value| -> rt::Result<Value> { Ok(#value) });
            return Ok((TokenStream::new(), Some(closure)));
        }
        let (setup, closure, returns) = self.key_function(key, item)?;
        if self.builtin_function(key) || self.builtin_method_read(key).is_some() {
            if !items.orders_builtin_keys(&self.resolve(), key, returns) {
                let function = match key {
                    Expr::Attribute(attr) => match attr.value.as_ref() {
                        Expr::Name(class) => format!("{}.{}", class.id, attr.attr),
                        _ => attr.attr.to_string(),
                    },
                    Expr::Name(name) => name.id.to_string(),
                    _ => bail!("{}: expected a builtin", self.location(key.start())),
                };
                return Err(Unsupported::operation(
                    call,
                    format!("ordering by the keys that `{function}` returns with `{name}`"),
                ));
            }
            return Ok((setup, Some(closure)));
        }
        ordering::check_key_return(&self.resolve(), call, key, name).map_err(reject)?;
        Ok((setup, Some(closure)))
    }

    // The name of `function` if it is a builtin that orders its arguments.
    pub(super) fn ordering_function(&self, function: &Expr) -> Option<&'static str> {
        ordering::ordering_function(&self.resolve(), function)
    }

    // Call `min`, `max` or `sorted` as a function value with `args`, which are
    // tagged values of `types`. One argument is an iterable of the values.
    pub(super) fn ordering_value(
        &self,
        function: &Expr,
        name: &str,
        args: &[TokenStream],
        types: &OrderItems<'db>,
    ) -> Result<Typed> {
        let single = args.len() == 1;
        types
            .check_ordering_value(&self.resolve(), function, name, single)
            .map_err(reject)?;
        let values = if single {
            quote!(rt::Source::from_value(#(#args)*)?.start()?)
        } else {
            quote!([#(#args),*].map(Ok))
        };
        if name == "sorted" {
            return Ok((quote!(rt::order::sorted(#values, false)?), RustType::List));
        }
        let order = format_ident!("{name}");
        Ok((quote!(rt::order::#order(#values)?), RustType::Value))
    }
}

#[cfg(test)]
mod tests;
