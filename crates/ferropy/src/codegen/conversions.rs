//! Calls of `int` on values that are not objects: numbers, `str` and `bytes`.
//! An object converts with its own methods, as [`protocols`](super::protocols)
//! does.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_text_size::Ranged;

use super::{Emitter, Unsupported, expr::Typed, operands::Operand};
use crate::rust_type::RustType;

impl Emitter<'_, '_> {
    // Emit `int()`, `int(value)` or `int(text, base)` as a `PyInt`. Only `str`
    // and `bytes` take a base.
    pub(super) fn int_call(&mut self, node: &impl Ranged, args: &[Operand]) -> Result<TokenStream> {
        let (value, base) = match args {
            [] => return Ok(quote!(PyInt::from(0))),
            [arg] => (self.borrowed_operand(arg)?, None),
            [arg, base] => (
                self.borrowed_operand(arg)?,
                Some(self.expected_operand(base, RustType::Int)?),
            ),
            _ => return Err(unsupported(node, "`int` with more than two arguments")),
        };
        int_of(node, value, base)
    }

    // Emit `float()` or `float(value)` as an `f64`.
    pub(super) fn float_call(
        &mut self,
        node: &impl Ranged,
        args: &[Operand],
    ) -> Result<TokenStream> {
        let value = match args {
            [] => return Ok(quote!(0.0_f64)),
            [arg] => self.borrowed_operand(arg)?,
            _ => return Err(unsupported(node, "`float` with more than one argument")),
        };
        float_of(node, value)
    }
}

// Emit the conversion of `value` to a `PyInt`, with `base` as the radix when
// given.
fn int_of(
    node: &impl Ranged,
    (value, ty): Typed,
    base: Option<TokenStream>,
) -> Result<TokenStream> {
    let text = matches!(ty, RustType::String | RustType::Bytes);
    if base.is_some() && !text {
        return Err(unsupported(
            node,
            "`int` with a base for a value that is not `str` or `bytes`",
        ));
    }
    let base = base.unwrap_or_else(|| quote!(PyInt::from(10)));
    Ok(match ty {
        RustType::Bool => quote!(PyInt::from(i64::from(#value))),
        RustType::Int => quote!(#value.clone()),
        RustType::Number => quote!(#value.truncate()?),
        RustType::F64 => quote!(PyNumber::Float(#value).truncate()?),
        RustType::String => quote!(rt::parse::int(&#value, &#base)?),
        RustType::Bytes => quote!(rt::parse::int_bytes(&#value, &#base)?),
        _ => {
            return Err(unsupported(
                node,
                "`int` of a value that is not known to be a number, `str` or `bytes`",
            ));
        }
    })
}

// Emit the conversion of `value` to an `f64`.
fn float_of(node: &impl Ranged, (value, ty): Typed) -> Result<TokenStream> {
    Ok(match ty {
        RustType::Bool => quote!(f64::from(u8::from(#value))),
        RustType::Int => quote!(PyNumber::from(#value.clone()).float()?),
        RustType::Number => quote!(#value.float()?),
        RustType::F64 => value,
        RustType::String => quote!(rt::parse::float(&#value)?),
        RustType::Bytes => quote!(rt::parse::float_bytes(&#value)?),
        _ => {
            return Err(unsupported(
                node,
                "`float` of a value that is not known to be a number, `str` or `bytes`",
            ));
        }
    })
}

fn unsupported(node: &impl Ranged, construct: &str) -> anyhow::Error {
    Unsupported::error(node, "unsupported-operation", construct, false)
}
