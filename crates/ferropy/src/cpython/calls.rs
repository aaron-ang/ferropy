use anyhow::Result;
use quote::quote;
use ruff_python_ast::{Expr, ExprAttribute, ExprCall};
use ruff_text_size::Ranged as _;

use super::callees;
use super::function::Emitter;
use super::sites;
use super::values::Value;
use crate::analysis;

impl Emitter<'_, '_> {
    /// `super().attr` in a method, or `super(class, instance).attr`, which
    /// `CPython` compiles to `LOAD_SUPER_ATTR`, or `None` for another
    /// attribute. `super()` alone reads the calling frame, so only this
    /// form of it runs natively.
    pub(super) fn super_attribute(&mut self, attribute: &ExprAttribute) -> Result<Option<Value>> {
        let Expr::Call(call) = &*attribute.value else {
            return Ok(None);
        };
        // As `can_optimize_super_call` decides.
        if !self.super_attr
            || attribute.attr.as_str() == "__class__"
            || !call.arguments.keywords.is_empty()
            || !analysis::builtin(self.model, &call.func, "super")
        {
            return Ok(None);
        }
        let (object, site) = match &*call.arguments.args {
            [] => {
                let Some(first) = self.first.clone() else {
                    return Ok(None);
                };
                let global = self.name("super", call.func.range()).into_object();
                let deref = self.free_site("__class__", call.range()).index();
                let first = self.name(&first, call.range()).into_object();
                let site = self.attribute_site(attribute.range, attribute, sites::SUPER_ATTR);
                let index = site.index();
                (
                    quote!({
                        let s = #global;
                        let o = #first;
                        supers::without_args(frame, &s, &o, #deref, #index)?
                    }),
                    site,
                )
            }
            [class, instance] if !class.is_starred_expr() && !instance.is_starred_expr() => {
                let global = self.name("super", call.func.range()).into_object();
                let class = self.expr(class)?.into_object();
                let instance = self.expr(instance)?.into_object();
                let site = self.attribute_site(attribute.range, attribute, sites::SUPER_ATTR);
                let call = site.on(&quote!(s.call1((c, o))));
                (
                    quote!({ let s = #global; let c = #class; let o = #instance; #call }),
                    site,
                )
            }
            _ => return Ok(None),
        };
        let name = self.attr_name(&attribute.attr);
        let get = site.on(&quote!(o.getattr(intern!(py, #name))));
        Ok(Some(Value::object(quote!({ let o = #object; #get }))))
    }

    pub(super) fn call(&mut self, call: &ExprCall) -> Result<Value> {
        if let Some(value) = self.collection_method(call)? {
            return Ok(value);
        }
        if let Some(value) = self.collection_len(call)? {
            return Ok(value);
        }
        // `super` reads the calling frame only without arguments.
        if call.arguments.args.is_empty() || !analysis::builtin(self.model, &call.func, "super") {
            callees::check(self.model, call)?;
        }
        let callee = match &*call.func {
            Expr::Name(name) => self.name(name.id.as_str(), name.range),
            func => self.expr(func)?,
        }
        .into_object();
        let mut args = Vec::new();
        for arg in &call.arguments.args {
            if let Expr::Starred(_) = arg {
                return Err(Self::block(arg.range(), "a starred argument"));
            }
            args.push(self.expr(arg)?.into_object());
        }
        let mut keywords = Vec::new();
        for keyword in &call.arguments.keywords {
            let Some(name) = &keyword.arg else {
                return Err(Self::block(keyword.range, "a `**` argument"));
            };
            let name = name.as_str();
            let value = self.expr(&keyword.value)?.into_object();
            keywords.push((name, value));
        }
        let site = match &*call.func {
            Expr::Attribute(attribute) => self.attribute_site(call.range(), attribute, sites::CALL),
            _ => self.site(call.range(), sites::CALL),
        };
        let keywords = keywords.into_iter().map(|(name, value)| {
            let set = site.on(&quote!(kw.set_item(intern!(py, #name), #value)));
            quote!(#set;)
        });
        let names: Vec<_> = (0..args.len()).map(|_| self.fresh("x")).collect();
        let args_tuple = if args.is_empty() {
            quote!(PyTuple::empty(py))
        } else {
            site.on(&quote!(PyTuple::new(py, [#(#names),*])))
        };
        // The callee, then each argument, then the keywords' values, as
        // `CPython` evaluates them.
        let code = if call.arguments.keywords.is_empty() {
            if args.is_empty() {
                let call = site.on(&quote!(f.call0()));
                quote!({ let f = #callee; #call })
            } else {
                let call = site.on(&quote!(f.call1(#args_tuple)));
                quote!({ let f = #callee; #(let #names = #args;)* #call })
            }
        } else {
            let call = site.on(&quote!(f.call(#args_tuple, Some(&kw))));
            quote!({
                let f = #callee;
                #(let #names = #args;)*
                let kw = PyDict::new(py);
                #(#keywords)*
                #call
            })
        };
        Ok(Value::object(code))
    }
}
