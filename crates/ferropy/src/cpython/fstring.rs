use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_db::source;
use ruff_python_ast::{
    ConversionFlag, ExprFString, FStringPartRef, InterpolatedStringElement,
    InterpolatedStringElements,
};
use ruff_text_size::TextRange;

use super::function::Emitter;
use super::sites::{self, ConstantUse};
use super::values::Value;

impl Emitter<'_, '_> {
    // The parser turns an escape of a lone surrogate, which a Rust string
    // cannot hold, into U+FFFD. Leave a literal with more U+FFFD than its
    // source spells to the source, which keeps the surrogate.
    pub(super) fn check_text(&self, range: TextRange, text: &str) -> Result<()> {
        let source = source::source_text(self.model.db(), self.model.file());
        let replacements = |text: &str| text.matches('\u{FFFD}').count();
        if replacements(text) > replacements(&source[range]) {
            return Err(Self::block(
                range,
                "a string that escapes a surrogate or U+FFFD",
            ));
        }
        Ok(())
    }

    fn constant_text(&mut self, range: TextRange, text: &str) -> Result<TokenStream> {
        self.check_text(range, text)?;
        let site = self
            .constant_site(range, ConstantUse::Text(text.to_owned()))
            .index();
        Ok(quote!({
            match frame.constant(#site)? {
                Some(value) => value,
                None => PyString::new(py, #text).into_any(),
            }
        }))
    }

    pub(super) fn fstring(&mut self, fstring: &ExprFString) -> Result<Value> {
        let mut parts = Vec::new();
        for part in &fstring.value {
            match part {
                FStringPartRef::Literal(literal) => {
                    let text = literal.value.as_ref();
                    parts.push(self.constant_text(literal.range, text)?);
                }
                FStringPartRef::FString(fstring) => {
                    self.elements(&fstring.elements, &mut parts)?;
                }
            }
        }
        let join = self.site(fstring.range, sites::JOIN);
        Ok(Value::object(
            join.on(&quote!(object::join(py, vec![#(#parts),*]))),
        ))
    }

    // Each field formats before the next one evaluates.
    pub(super) fn elements(
        &mut self,
        elements: &InterpolatedStringElements,
        parts: &mut Vec<TokenStream>,
    ) -> Result<()> {
        for element in elements {
            match element {
                InterpolatedStringElement::Literal(literal) => {
                    let text = literal.value.as_ref();
                    parts.push(self.constant_text(literal.range, text)?);
                }
                InterpolatedStringElement::Interpolation(field) => {
                    if field.debug_text.is_some() {
                        return Err(Self::block(field.range, "a `=` replacement field"));
                    }
                    let value = self.expr(&field.expression)?.into_object();
                    let convert = self.site(field.range, sites::CONVERT);
                    let value = match field.conversion {
                        ConversionFlag::None => value,
                        ConversionFlag::Str => {
                            let value = convert.on(&quote!((#value).str()));
                            quote!(#value.into_any())
                        }
                        ConversionFlag::Repr => {
                            let value = convert.on(&quote!((#value).repr()));
                            quote!(#value.into_any())
                        }
                        ConversionFlag::Ascii => convert.on(&quote!(object::ascii(&#value))),
                    };
                    let spec = if let Some(spec) = &field.format_spec {
                        let mut spec_parts = Vec::new();
                        self.elements(&spec.elements, &mut spec_parts)?;
                        let join = self.site(spec.range, sites::JOIN);
                        let joined = join.on(&quote!(object::join(py, vec![#(#spec_parts),*])));
                        quote!(Some(&#joined))
                    } else {
                        quote!(None)
                    };
                    let format = self.site(field.range, sites::FORMAT);
                    let formatted = format.on(&quote!(object::format(&v, #spec)));
                    parts.push(quote!({ let v = #value; #formatted }));
                }
            }
        }
        Ok(())
    }
}
