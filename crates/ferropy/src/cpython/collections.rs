use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, ExprDict, ExprSubscript};
use ruff_text_size::{Ranged as _, TextRange};

use super::function::Emitter;
use super::sites::{self, ConstantUse};
use super::values::{Repr, Shape, Value};
use crate::analysis;

/// A subscript's container and key, as ty proves their shapes, which pick
/// the runtime function that runs the subscript.
#[derive(Clone, Copy)]
pub(super) struct Item {
    container: Option<Shape>,
    key: Option<Shape>,
}

impl Item {
    // A `list` reads an `int` key without a lookup, held as an `Int`.
    fn int_key(self) -> bool {
        self.container == Some(Shape::List) && self.key.is_some_and(Shape::integral)
    }

    /// The evaluated key, held as [`Item::load`] and [`Item::store`] read
    /// it as `k`.
    pub(super) fn key(self, key: Value) -> TokenStream {
        if self.int_key() {
            key.into_repr(Repr::Int)
        } else {
            key.into_object()
        }
    }

    /// `o[k]`, as a `PyResult`, for the evaluated container `o` and key `k`.
    pub(super) fn load(self) -> TokenStream {
        match self.container {
            Some(Shape::Dict) => quote!(dict::get_item(&o, &k)),
            _ if self.int_key() => quote!(list::get_item(&o, &k)),
            _ => quote!(o.get_item(&k)),
        }
    }

    /// `o[k] = value`, as a `PyResult`, for the evaluated container `o` and
    /// key `k`.
    pub(super) fn store(self, value: &TokenStream) -> TokenStream {
        match self.container {
            Some(Shape::Dict) => quote!(dict::set_item(&o, k, #value)),
            _ if self.int_key() => quote!(o.set_item(k.into_object(py), #value)),
            _ => quote!(o.set_item(k, #value)),
        }
    }
}

impl Emitter<'_, '_> {
    /// The shapes of `subscript`'s container and key, where ty proves them.
    pub(super) fn item(&self, subscript: &ExprSubscript) -> Item {
        Item {
            container: self.shape(&*subscript.value).ok(),
            key: self.shape(&*subscript.slice).ok(),
        }
    }

    pub(super) fn subscript(&mut self, subscript: &ExprSubscript) -> Result<Value> {
        if let Some(value) = self.native_subscript(subscript)? {
            return Ok(value);
        }
        let item = self.item(subscript);
        let object = self.expr(&subscript.value)?.into_object();
        let key = item.key(self.expr(&subscript.slice)?);
        let get = self
            .site(subscript.range, sites::SUBSCRIPT)
            .on(&item.load());
        Ok(Value::object(
            quote!({ let o = #object; let k = #key; #get }),
        ))
    }

    /// `xs.append(item)` on a `list`, or `d.get(key)` or `d.get(key,
    /// default)` on a `dict`, which load the method as a runtime function
    /// that calls an exact `list`'s or `dict`'s own, or `None` for another
    /// call.
    pub(super) fn collection_method(&mut self, call: &ExprCall) -> Result<Option<Value>> {
        let Expr::Attribute(attribute) = &*call.func else {
            return Ok(None);
        };
        let args = &call.arguments.args;
        if !call.arguments.keywords.is_empty() || args.iter().any(Expr::is_starred_expr) {
            return Ok(None);
        }
        let shape = self.shape(&*attribute.value).ok();
        if shape == Some(Shape::List)
            && attribute.attr.as_str() == "append"
            && let Some(value) = self.native_append(&attribute.value, args, call.range())?
        {
            return Ok(Some(value));
        }
        let (method, append) = match (shape, attribute.attr.as_str(), args.len()) {
            (Some(Shape::List), "append", 1) => (quote!(list::Append), true),
            (Some(Shape::Dict), "get", 1 | 2) => (quote!(dict::Get), false),
            _ => return Ok(None),
        };
        let object = self.expr(&attribute.value)?.into_object();
        let load = self.attribute_site(attribute.range, attribute, sites::LOAD_ATTR);
        let load = load.on(&quote!(#method::load(#object)));
        let values = args
            .iter()
            .map(|arg| Ok(self.expr(arg)?.into_object()))
            .collect::<Result<Vec<_>>>()?;
        let names: Vec<_> = (0..values.len()).map(|_| self.fresh("x")).collect();
        let site = self.attribute_site(call.range(), attribute, sites::CALL);
        let call = match (append, &*names) {
            (true, [item]) => quote!(m.call(#item)),
            (false, [key]) => quote!(m.call(#key, None)),
            (false, [key, default]) => quote!(m.call(#key, Some(#default))),
            _ => unreachable!("`append` takes one argument and `get` one or two"),
        };
        let call = site.on(&call);
        // The method loads before the arguments are evaluated.
        Ok(Some(Value::object(
            quote!({ let m = #load; #(let #names = #values;)* #call }),
        )))
    }

    /// `len(value)` of a `list` or a `dict`, where `len` names the builtin
    /// unless the program rebinds it at run time, or `None` for another call.
    pub(super) fn collection_len(&mut self, call: &ExprCall) -> Result<Option<Value>> {
        let [arg] = &*call.arguments.args else {
            return Ok(None);
        };
        if !call.arguments.keywords.is_empty()
            || arg.is_starred_expr()
            || !analysis::builtin(self.model, &call.func, "len")
        {
            return Ok(None);
        }
        let module = match self.shape(arg).ok() {
            Some(Shape::List) => quote!(list),
            Some(Shape::Dict) => quote!(dict),
            _ => return Ok(None),
        };
        let len = self.name("len", call.func.range()).into_object();
        if let Some(value) = self.native_len(&len, arg, call.range()) {
            return Ok(Some(value));
        }
        let value = self.expr(arg)?.into_object();
        let call = self
            .site(call.range(), sites::CALL)
            .on(&quote!(#module::len(&f, x)));
        Ok(Some(Value::new(
            quote!({ let f = #len; let x = #value; #call }),
            Repr::Int,
        )))
    }

    pub(super) fn slice_part(&mut self, part: Option<&Expr>) -> Result<TokenStream> {
        let Some(part) = part else {
            return Ok(quote!(None));
        };
        let code = self.expr(part)?.into_object();
        Ok(quote!(Some(&#code)))
    }

    pub(super) fn display(
        &mut self,
        range: TextRange,
        items: &[Expr],
        kind: &TokenStream,
    ) -> Result<Value> {
        let items = self.items(items)?;
        let count = items.len();
        let build = self
            .site(range, sites::DISPLAY)
            .on(&quote!(#kind::new(py, items)));
        Ok(Value::object(quote!({
            let items: [Bound<'py, PyAny>; #count] = [#(#items),*];
            #build.into_any()
        })))
    }

    pub(super) fn dict(&mut self, dict: &ExprDict) -> Result<Value> {
        let constant = self.constant_site(dict.range, ConstantUse::DictKeys(dict.items.len()));
        let constant = constant.index();
        let saved_keys = self.fresh("keys");
        let mut entries = Vec::new();
        for (index, item) in dict.items.iter().enumerate() {
            let Some(key) = &item.key else {
                return Err(Self::block(item.value.range(), "a `**` entry"));
            };
            let original = self.expr(key)?.into_object();
            let key = quote!({
                match &#saved_keys {
                    Some(keys) => keys.get_item(#index)?,
                    None => #original,
                }
            });
            let value = self.expr(&item.value)?.into_object();
            entries.push((key, value));
        }
        let (keys, values): (Vec<_>, Vec<_>) = entries.into_iter().unzip();
        let key_names: Vec<_> = (0..keys.len())
            .map(|index| format_ident!("k{index}"))
            .collect();
        let value_names: Vec<_> = (0..keys.len())
            .map(|index| format_ident!("v{index}"))
            .collect();
        let site = self.site(dict.range, sites::DICT);
        let inserts = key_names
            .iter()
            .zip(&value_names)
            .map(|(key, value)| site.on(&quote!(d.set_item(#key, #value))));
        // `BUILD_MAP` evaluates every entry before it inserts any.
        Ok(Value::object(quote!({
            let #saved_keys = frame.constant(#constant)?;
            #(let #key_names = #keys; let #value_names = #values;)*
            let d = PyDict::new(py);
            #(#inserts;)*
            d.into_any()
        })))
    }

    pub(super) fn items(&mut self, items: &[Expr]) -> Result<Vec<TokenStream>> {
        items
            .iter()
            .map(|item| {
                if let Expr::Starred(_) = item {
                    return Err(Self::block(item.range(), "a starred item"));
                }
                Ok(self.expr(item)?.into_object())
            })
            .collect()
    }
}
