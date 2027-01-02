//! The builtins and methods that order values, which the runtime's `order`
//! module runs.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};

use super::arguments::KeywordArg;
use super::expr::{self, Typed};
use super::iteration::KindExt;
use super::operands::{CallSite, Operand};
use super::{Emitter, Unsupported};
use ferropy_hir::query::{OrderRejection, OrderSource};
use ferropy_hir::rust_type::RustType;
use ferropy_hir::span::Spanned;

// The keyword arguments of an ordering call. A `key` of `None` is no key.
#[derive(Default)]
struct Keywords<'a> {
    default: Option<Operand<'a>>,
    reverse: Option<Operand<'a>>,
    key: Option<Operand<'a>>,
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

pub(super) fn reject(rejection: OrderRejection) -> anyhow::Error {
    match rejection {
        OrderRejection::Operation { range, construct } => Unsupported::operation(&range, construct),
        OrderRejection::Planned { range, construct } => Unsupported::planned(&range, construct),
    }
}

impl Emitter<'_> {
    // Emit `min` or `max` over one iterable, with an optional default, or
    // over two or more arguments.
    pub(super) fn extreme(
        &mut self,
        call: CallSite<'_>,
        args: &[Operand],
        keywords: &[KeywordArg],
        name: &str,
        inferred: RustType,
    ) -> Result<Typed> {
        let keywords = self.order_keywords(keywords, &["default", "key"])?;
        let suffix = if keywords.key.is_some() { "_by" } else { "" };
        let function = format_ident!("{name}{suffix}");
        let code = match args {
            [iterable] => {
                let keyed = keywords.key.is_some();
                let (iterable, values, items) =
                    self.ordered_iterable(call, iterable, name, keyed)?;
                let (setup, key) = self.key(call, keywords.key.as_ref(), name, &items)?;
                let arguments = key.into_iter().collect::<Vec<_>>();
                // CPython evaluates the default before it iterates.
                if let Some(default) = &keywords.default {
                    let default = self.boxed_operand(default)?;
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
            [first, _, ..] if keywords.default.is_none() => {
                let items = self.order_items_from_operands(args);
                let (setup, key) = self.key(call, keywords.key.as_ref(), name, &items)?;
                if key.is_none() {
                    let result = self.order_items_from_call_result(call);
                    self.check_ordered_items(&result, call, name, first)?;
                }
                let mut values = Vec::new();
                for arg in args {
                    values.push(self.boxed_operand(arg)?);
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
    pub(super) fn sorted(
        &mut self,
        call: CallSite<'_>,
        args: &[Operand],
        keywords: &[KeywordArg],
    ) -> Result<Typed> {
        let [iterable] = args else {
            bail!("{}: invalid `sorted` call", self.location(call.start()))
        };
        let keywords = self.order_keywords(keywords, &["reverse", "key"])?;
        let keyed = keywords.key.is_some();
        let (iterable, values, items) = self.ordered_iterable(call, iterable, "sorted", keyed)?;
        let (setup, key) = self.key(call, keywords.key.as_ref(), "sorted", &items)?;
        let reverse = self.reverse(keywords.reverse.as_ref())?;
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

    // Emit `list.sort` on the list that `receiver` names.
    pub(super) fn sort(
        &mut self,
        call: CallSite<'_>,
        receiver: &Operand,
        args: &[Operand],
        keywords: &[KeywordArg],
    ) -> Result<Typed> {
        if !args.is_empty() {
            bail!("{}: invalid `list.sort` call", self.location(call.start()));
        }
        let keywords = self.order_keywords(keywords, &["reverse", "key"])?;
        let items = self.order_items_from_list_operand(receiver);
        let (setup, key) = self.key(call, keywords.key.as_ref(), "list.sort", &items)?;
        if key.is_none() {
            self.check_ordered_items(&items, call, "list.sort", receiver)?;
        }
        let (list, _) = self.borrowed_operand(receiver)?;
        let reverse = self.reverse(keywords.reverse.as_ref())?;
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
        call: CallSite<'_>,
        iterable: &Operand,
        name: &str,
        keyed: bool,
    ) -> Result<(TokenStream, TokenStream, OrderSource)> {
        let iterated = self.iterated(iterable)?;
        let is_dict_items = iterated.kind.is_dict_items();
        let types = self.order_items_from_iterable_operand(
            call,
            iterable,
            name,
            keyed,
            iterated.kind.clone(),
        );
        let held = iterated.held();
        let place = iterated.kind.handle(&format_ident!("values"));
        let Some(pass) = self.pass(iterated.kind, place)? else {
            let python = self
                .operand_python_type(iterable)
                .unwrap_or_else(|| "unknown".to_owned());
            return Err(Unsupported::planned(
                iterable,
                format!("`{name}` over `{python}`"),
            ));
        };
        if !keyed {
            self.check_ordered_items(&types, call, name, iterable)?;
        }
        let types = if is_dict_items {
            OrderSource::WithoutDictItems(Box::new(types))
        } else {
            types
        };
        Ok((held, pass.values(), types))
    }

    // Emit the `reverse` keyword argument, which defaults to `False`.
    fn reverse(&mut self, reverse: Option<&Operand>) -> Result<TokenStream> {
        reverse.map_or_else(
            || Ok(quote!(false)),
            |reverse| self.expected_operand(reverse, RustType::Bool),
        )
    }

    // Read the keyword arguments of an ordering call, which the gate limits
    // to `accepted`.
    fn order_keywords<'c>(
        &self,
        raw_keywords: &[KeywordArg<'c>],
        accepted: &[&str],
    ) -> Result<Keywords<'c>> {
        let mut keywords = Keywords::default();
        for keyword in raw_keywords {
            let name = keyword.name.filter(|name| accepted.contains(name));
            match name {
                Some("default") => keywords.default = Some(keyword.value.clone()),
                Some("reverse") => keywords.reverse = Some(keyword.value.clone()),
                Some("key") if keyword.value.is_none_literal() => {}
                Some("key") => {
                    keywords.key = Some(keyword.value.clone());
                    keywords.key_first = keywords.default.is_none() && keywords.reverse.is_none();
                }
                _ => bail!("{}: keyword arguments", self.location(keyword.start)),
            }
        }
        Ok(keywords)
    }

    // Emit a `key` function as a closure from a value to its key, which
    // must be orderable, after the statements that run where the key
    // is. `items` are the types of the values, where ty exposes them.
    fn key(
        &mut self,
        call: CallSite<'_>,
        key: Option<&Operand>,
        name: &str,
        items: &OrderSource,
    ) -> Result<(TokenStream, Option<TokenStream>)> {
        let Some(key) = key else {
            return Ok((TokenStream::new(), None));
        };
        let item = self.frontend.order_joined_rust_type(self.ctx(), items);
        if let Some(function) = self.ordering_function_operand(key) {
            let value = &[quote!(item.clone())];
            let value = expr::boxed(self.ordering_value(key, function, value, items)?);
            let closure = quote!(|item: &Value| -> rt::Result<Value> { Ok(#value) });
            return Ok((TokenStream::new(), Some(closure)));
        }
        let (setup, closure, returns) = self.key_function_operand(key, item)?;
        if self.is_builtin_key_operand(key) {
            if !self.orders_builtin_keys_operand(items, key, returns) {
                let function = self.builtin_key_name(key)?;
                return Err(Unsupported::operation(
                    &call,
                    format!("ordering by the keys that `{function}` returns with `{name}`"),
                ));
            }
            return Ok((setup, Some(closure)));
        }
        self.check_key_return_operand(call, key, name)?;
        Ok((setup, Some(closure)))
    }

    // Call `min`, `max` or `sorted` as a function value with `args`, which are
    // tagged values of `types`. One argument is an iterable of the values.
    pub(super) fn ordering_value(
        &self,
        function: &Operand,
        name: &str,
        args: &[TokenStream],
        types: &OrderSource,
    ) -> Result<Typed> {
        let single = args.len() == 1;
        self.check_ordering_value_operand(types, function, name, single)?;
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
