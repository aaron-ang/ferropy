//! `str`: the methods of text, which are free functions of `rt::strings` over
//! a `&str`.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute, ExprCall, Keyword};
use ruff_text_size::Ranged;

use super::arguments::{self, Arguments, unsupported};
use super::expr::Typed;
use super::{Emitter, operands::Operand};
use crate::rust_type::RustType;

/// Report whether [`Emitter::str_method_of`] emits method `name` of a value of
/// type `receiver`.
pub(super) fn method(receiver: RustType, name: &str) -> bool {
    receiver == RustType::String
        && matches!(
            name,
            "find" | "rfind" | "index" | "rindex" | "count" | "startswith" | "endswith"
        )
}

impl Emitter<'_, '_> {
    // Emit a call of a method of `str`.
    pub(super) fn str_method(&mut self, call: &ExprCall, attr: &ExprAttribute) -> Result<Typed> {
        let receiver = self.borrowed(&attr.value)?;
        let args = call.arguments.args.iter().map(Operand::Expr).collect();
        let python = self.python_type(&attr.value);
        self.str_method_of(
            attr,
            receiver,
            &python,
            &attr.attr,
            args,
            &call.arguments.keywords,
        )
    }

    // Emit method `name` of a `str` receiver whose Python type is `python`.
    pub(super) fn str_method_of(
        &mut self,
        node: &impl Ranged,
        (mut value, _): Typed,
        python: &str,
        name: &str,
        args: Vec<Operand>,
        keywords: &[Keyword],
    ) -> Result<Typed> {
        let names = arguments::parameters(Some(RustType::String), name).unwrap_or_default();
        let count = args.len() + keywords.len();
        let arguments = self.arguments(names, args, keywords, Some(&mut value))?;
        let typed = self.str_search(&value, name, &arguments)?;
        let Some((code, ty)) = typed else {
            let construct = if count == 0 {
                format!("method `{name}` of `{python}`")
            } else {
                format!("method `{name}` of `{python}` with these arguments")
            };
            return Err(unsupported(node, construct));
        };
        Ok((arguments.setup.block(code), ty))
    }

    // Emit a method that searches or tests `str`.
    fn str_search(
        &mut self,
        value: &TokenStream,
        name: &str,
        arguments: &Arguments,
    ) -> Result<Option<Typed>> {
        let function = format_ident!("{name}");
        let Some(needle) = arguments.get(0) else {
            return Ok(None);
        };
        Ok(Some(match name {
            "find" | "rfind" | "count" => {
                let needle = self.text_operand(needle)?;
                let within = self.bounds(arguments)?;
                (
                    quote!(rt::strings::#function(&#value, #needle, #within)),
                    RustType::Int,
                )
            }
            "index" | "rindex" => {
                let function = format_ident!("{name}_of");
                let needle = self.text_operand(needle)?;
                let within = self.bounds(arguments)?;
                (
                    quote!(rt::strings::#function(&#value, #needle, #within)?),
                    RustType::Int,
                )
            }
            "startswith" | "endswith" => {
                let affix = self.boxed_operand(needle)?;
                let within = self.bounds(arguments)?;
                (
                    quote!(rt::strings::#function(&#value, &#affix, #within)?),
                    RustType::Bool,
                )
            }
            _ => return Ok(None),
        }))
    }

    // The bounds of a search, which `None` leaves open.
    fn bounds(&mut self, arguments: &Arguments) -> Result<TokenStream> {
        let bounds = [arguments.get(1), arguments.get(2)]
            .into_iter()
            .map(|bound| match bound {
                Some(bound) => self.expected_operand(bound, RustType::Int.optional()),
                None => Ok(quote!(None)),
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(quote!(rt::Slice::new(#(#bounds,)* None)?))
    }

    // A `&str` operand: a literal stays a literal, and a `str` is borrowed.
    fn text_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        if let Operand::Expr(Expr::StringLiteral(literal)) = operand {
            let text = literal.value.to_str();
            return Ok(quote!(#text));
        }
        let (value, ty) = self.borrowed_operand(operand)?;
        let value = if ty == RustType::String {
            value
        } else {
            self.converted((value, ty), RustType::String, operand.start())?
        };
        Ok(quote!(&#value))
    }
}
