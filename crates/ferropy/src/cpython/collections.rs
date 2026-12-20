use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprDict};
use ruff_text_size::{Ranged as _, TextRange};

use super::function::Emitter;
use super::sites;
use super::values::Value;

impl Emitter<'_, '_> {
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
        let mut entries = Vec::new();
        for item in &dict.items {
            let Some(key) = &item.key else {
                return Err(Self::block(item.value.range(), "a `**` entry"));
            };
            let key = self.expr(key)?.into_object();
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
