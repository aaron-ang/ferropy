//! Emit f-strings as Rust `format!` calls.

use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::quote;
use ruff_python_ast::{
    ConversionFlag, Expr, ExprFString, FStringPartRef, InterpolatedElement,
    InterpolatedStringElement,
};
use ruff_text_size::Ranged;

use super::{Emitter, expr};
use crate::rust_type::RustType;

// A `format!` template and its arguments, in source order.
#[derive(Default)]
struct Template {
    text: String,
    // The literal text alone, used when the f-string has no fields.
    literal: String,
    args: Vec<TokenStream>,
}

impl Template {
    fn literal(&mut self, text: &str) {
        self.literal.push_str(text);
        self.text
            .push_str(&text.replace('{', "{{").replace('}', "}}"));
    }

    fn field(&mut self, arg: TokenStream) {
        self.text.push_str("{}");
        self.args.push(arg);
    }
}

impl Emitter<'_, '_> {
    // Python formats each field before it evaluates the next one. Every
    // argument is already text or a copied number, so `format!`, which
    // evaluates its arguments first, keeps that order.
    pub(super) fn fstring(&mut self, fstring: &ExprFString) -> Result<TokenStream> {
        let mut template = Template::default();
        for part in &fstring.value {
            match part {
                FStringPartRef::Literal(literal) => template.literal(&literal.value),
                FStringPartRef::FString(fstring) => {
                    for element in &fstring.elements {
                        match element {
                            InterpolatedStringElement::Literal(literal) => {
                                template.literal(&literal.value);
                            }
                            InterpolatedStringElement::Interpolation(field) => {
                                self.field(field, &mut template)?;
                            }
                        }
                    }
                }
            }
        }
        if template.args.is_empty() {
            let text = template.literal;
            return Ok(quote!(String::from(#text)));
        }
        let text = Literal::string(&template.text);
        let args = template.args;
        Ok(quote!(format!(#text, #(#args),*)))
    }

    fn field(&mut self, field: &InterpolatedElement, template: &mut Template) -> Result<()> {
        let spec = field.format_spec.as_ref();
        if spec.is_some_and(|spec| !spec.elements.is_empty()) {
            bail!("{}: unsupported format spec", self.location(field.start()));
        }
        // `{x=}` writes its source text and, without a conversion or spec,
        // the value's `repr`.
        let mut conversion = field.conversion;
        if let Some(debug) = &field.debug_text {
            template.literal(debug.as_str());
            if conversion == ConversionFlag::None && spec.is_none() {
                conversion = ConversionFlag::Repr;
            }
        }
        let text = self.converted(&field.expression, conversion)?;
        template.field(text);
        Ok(())
    }

    // Convert a field's value to text as `str`, `repr` or `ascii` does.
    fn converted(&mut self, value: &Expr, conversion: ConversionFlag) -> Result<TokenStream> {
        // Boxing an optional local takes ownership, so read a copy.
        let (value, ty) = if matches!(self.ty(value)?, RustType::Optional(_)) {
            self.expr(value)?
        } else {
            self.borrowed(value)?
        };
        let quoted = matches!(conversion, ConversionFlag::Repr | ConversionFlag::Ascii);
        // Only text differs between `str` and `repr`, and only text and
        // containers can hold code points outside ASCII.
        let repr = match ty {
            RustType::String if quoted => quote!(rt::strings::repr(&#value)),
            RustType::Value | RustType::None | RustType::Optional(_) if quoted => {
                let value = expr::boxed((value, ty));
                quote!(#value.repr()?)
            }
            _ if ty.is_numeric() => return Ok(expr::displayed((value, ty))),
            _ => expr::displayed((value, ty)),
        };
        Ok(if conversion == ConversionFlag::Ascii {
            quote!(rt::strings::ascii(&#repr))
        } else {
            repr
        })
    }
}
