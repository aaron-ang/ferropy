//! `str`: the methods of text, which are free functions of `rt::strings` over
//! a `&str`.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute, ExprCall, Keyword};
use ruff_text_size::Ranged;
use ty_python_semantic::SemanticModel;

use super::arguments::Arguments;
use super::expr::{self, Typed};
use super::{Emitter, Unsupported, operands::Operand, sequence::Sequence};
use crate::analysis;
use crate::rust_type::RustType;

/// Report whether [`Emitter::str_method_of`] emits method `name` of a value of
/// type `receiver`.
pub(super) fn method(receiver: RustType, name: &str) -> bool {
    receiver == RustType::String
        && matches!(
            name,
            "find"
                | "rfind"
                | "index"
                | "rindex"
                | "count"
                | "startswith"
                | "endswith"
                | "split"
                | "rsplit"
                | "splitlines"
                | "partition"
                | "rpartition"
                | "strip"
                | "lstrip"
                | "rstrip"
                | "join"
                | "removeprefix"
                | "removesuffix"
                | "replace"
                | "center"
                | "ljust"
                | "rjust"
                | "zfill"
                | "expandtabs"
                | "upper"
                | "lower"
                | "casefold"
                | "capitalize"
                | "title"
                | "swapcase"
                | "islower"
                | "isupper"
                | "istitle"
                | "isalpha"
                | "isdecimal"
                | "isdigit"
                | "isnumeric"
                | "isalnum"
                | "isascii"
                | "isspace"
                | "isprintable"
                | "isidentifier"
                | "translate"
                | "maketrans"
        )
}

/// Report whether `callee` is `str.maketrans`, which `str` itself provides.
pub(crate) fn class_method(model: &SemanticModel, callee: &Expr) -> bool {
    callee.as_attribute_expr().is_some_and(|attr| {
        attr.attr.as_str() == "maketrans"
            && analysis::builtin_class(model, &attr.value) == Some("Str")
    })
}

impl Emitter<'_, '_> {
    // Emit `str.maketrans` with one dict, or with two or three strings.
    pub(super) fn str_maketrans(
        &mut self,
        node: &impl Ranged,
        operands: &[Operand],
    ) -> Result<Typed> {
        let code = match operands {
            [table] => {
                let at = table.start();
                let (table, ty) = self.borrowed_operand(table)?;
                let table = match ty {
                    RustType::Dict => table,
                    RustType::Value => self.converted((table, ty), RustType::Dict, at)?,
                    _ => {
                        let construct = "`str.maketrans` of this argument";
                        return Err(Unsupported::operation(node, construct));
                    }
                };
                quote!(rt::strings::maketrans_dict(&#table)?)
            }
            [from, to] | [from, to, _] => {
                let from = self.text_operand(from)?;
                let to = self.text_operand(to)?;
                let delete = self.optional_text(operands.get(2))?;
                quote!(rt::strings::maketrans_strings(#from, #to, #delete)?)
            }
            _ => {
                return Err(Unsupported::operation(
                    node,
                    "`str.maketrans` with these arguments",
                ));
            }
        };
        Ok((code, RustType::Dict))
    }

    // Emit a method of `str`.
    pub(super) fn str_method(&mut self, call: &ExprCall, attr: &ExprAttribute) -> Result<Typed> {
        let receiver = self.borrowed(&attr.value)?;
        if attr.attr.as_str() == "maketrans" {
            let (text, _) = receiver;
            self.check_no_keywords(call)?;
            let args = call.arguments.args.iter().map(Operand::Expr);
            let (table, ty) = self.str_maketrans(call, &args.collect::<Vec<_>>())?;
            return Ok((quote!({ let _ = &#text; #table }), ty));
        }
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
        let count = args.len() + keywords.len();
        let arguments = self.arguments(
            Some(RustType::String),
            name,
            args,
            keywords,
            Some(&mut value),
        )?;
        let typed = match self.str_search(&value, name, &arguments)? {
            Some(typed) => Some(typed),
            None => match self.str_split(&value, name, &arguments)? {
                Some(typed) => Some(typed),
                None => match self.str_change(&value, name, &arguments)? {
                    Some(typed) => Some(typed),
                    None => Self::str_case(&value, name, &arguments),
                },
            },
        };
        let Some((code, ty)) = typed else {
            let construct = if count == 0 {
                format!("method `{name}` of `{python}`")
            } else {
                format!("method `{name}` of `{python}` with these arguments")
            };
            return Err(Unsupported::operation(node, construct));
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
        let Some(needle) = arguments.get(0) else {
            return Ok(None);
        };
        Ok(Some(match name {
            "find" | "rfind" | "count" => {
                let function = format_ident!("{name}");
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
                let code = if self.operand_type(needle)? == RustType::String {
                    let function = format_ident!("{name}");
                    let affix = self.text_operand(needle)?;
                    let within = self.bounds(arguments)?;
                    quote!(rt::strings::#function(&#value, #affix, #within))
                } else {
                    let function = format_ident!("{name}_any");
                    let affixes = self.boxed_operand(needle)?;
                    let within = self.bounds(arguments)?;
                    quote!(rt::strings::#function(&#value, &#affixes, #within)?)
                };
                (code, RustType::Bool)
            }
            _ => return Ok(None),
        }))
    }

    // Emit a method that splits or joins `str`.
    fn str_split(
        &mut self,
        value: &TokenStream,
        name: &str,
        arguments: &Arguments,
    ) -> Result<Option<Typed>> {
        let function = format_ident!("{name}");
        let first = arguments.get(0);
        Ok(Some(match (name, first) {
            ("split" | "rsplit", _) => {
                let separator = self.optional_text(first)?;
                let limit = self.count_operand(arguments.get(1), -1)?;
                (
                    quote!(rt::strings::#function(&#value, #separator, #limit)?),
                    RustType::List,
                )
            }
            ("splitlines", _) => {
                let keep = if let Some(keep) = first {
                    self.expected_operand(keep, RustType::Bool)?
                } else {
                    quote!(false)
                };
                (
                    quote!(rt::strings::splitlines(&#value, #keep)),
                    RustType::List,
                )
            }
            ("partition" | "rpartition", Some(separator)) => {
                let separator = self.text_operand(separator)?;
                (
                    quote!(rt::strings::#function(&#value, #separator)?),
                    RustType::Tuple,
                )
            }
            ("strip" | "lstrip" | "rstrip", _) => {
                let characters = self.optional_text(first)?;
                (
                    quote!(rt::strings::#function(&#value, #characters)),
                    RustType::String,
                )
            }
            ("join", Some(parts)) => {
                let parts = self.source_operand(parts)?;
                (
                    quote!(rt::strings::join(&#value, #parts)?),
                    RustType::String,
                )
            }
            _ => return Ok(None),
        }))
    }

    // Emit a method that makes new text from `str`.
    fn str_change(
        &mut self,
        value: &TokenStream,
        name: &str,
        arguments: &Arguments,
    ) -> Result<Option<Typed>> {
        let function = format_ident!("{name}");
        let first = arguments.get(0);
        Ok(Some(match (name, first) {
            ("removeprefix" | "removesuffix", Some(affix)) => {
                let affix = self.text_operand(affix)?;
                (
                    quote!(rt::strings::#function(&#value, #affix)),
                    RustType::String,
                )
            }
            ("replace", Some(old)) => {
                let Some(new) = arguments.get(1) else {
                    return Ok(None);
                };
                let (old, new) = (self.text_operand(old)?, self.text_operand(new)?);
                let limit = self.count_operand(arguments.get(2), -1)?;
                (
                    quote!(rt::strings::replace(&#value, #old, #new, #limit)?),
                    RustType::String,
                )
            }
            ("translate", Some(table)) => {
                let range = table.range();
                let (table, ty) = self.borrowed_operand(table)?;
                let code = match ty {
                    RustType::Dict => quote!(rt::strings::translate(&#value, &#table)?),
                    RustType::List | RustType::Tuple => {
                        let mut sequence = Sequence::default();
                        let text = sequence.bind("text", quote!(&#value));
                        let table = sequence.bind("table", quote!(&#table));
                        sequence.block(
                            quote!(rt::strings::translate_with(#text, |key| #table.get(&key))?),
                        )
                    }
                    _ => {
                        let Some(receivers) = ty.receivers() else {
                            return Ok(None);
                        };
                        let key = (quote!(key), RustType::Int);
                        let item = self.object_get(range, receivers, &key, RustType::Value)?;
                        let item = expr::boxed(item);
                        let mut sequence = Sequence::default();
                        let text = sequence.bind("text", quote!(&#value));
                        sequence.bind("target", quote!(#table.clone()));
                        sequence.block(quote!(rt::strings::translate_with(#text, |key| Ok(#item))?))
                    }
                };
                (code, RustType::String)
            }
            ("center" | "ljust" | "rjust", Some(width)) => {
                let width = self.index_operand(width)?;
                let fill = if let Some(fill) = arguments.get(1) {
                    self.text_operand(fill)?
                } else {
                    quote!(" ")
                };
                (
                    quote!(rt::strings::#function(&#value, #width, #fill)?),
                    RustType::String,
                )
            }
            ("zfill", Some(width)) => {
                let width = self.index_operand(width)?;
                (
                    quote!(rt::strings::zfill(&#value, #width)?),
                    RustType::String,
                )
            }
            ("expandtabs", _) => {
                let size = self.count_operand(first, 8)?;
                (
                    quote!(rt::strings::expandtabs(&#value, #size)?),
                    RustType::String,
                )
            }
            _ => return Ok(None),
        }))
    }

    // Emit a method that takes no argument and changes or tests the case or
    // kind of `str`.
    fn str_case(value: &TokenStream, name: &str, arguments: &Arguments) -> Option<Typed> {
        if arguments.get(0).is_some() {
            return None;
        }
        let function = format_ident!("{name}");
        let ty = match name {
            "upper" | "lower" | "casefold" | "capitalize" | "title" | "swapcase" => {
                RustType::String
            }
            "islower" | "isupper" | "istitle" | "isalpha" | "isdecimal" | "isdigit"
            | "isnumeric" | "isalnum" | "isascii" | "isspace" | "isprintable" | "isidentifier" => {
                RustType::Bool
            }
            _ => return None,
        };
        Some((quote!(rt::strings::#function(&#value)), ty))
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

    // An optional `&str` operand, where an omitted or `None` one is `None`.
    fn optional_text(&mut self, operand: Option<&Operand>) -> Result<TokenStream> {
        let Some(operand) = operand else {
            return Ok(quote!(None));
        };
        if let Operand::Expr(Expr::StringLiteral(literal)) = operand {
            let text = literal.value.to_str();
            return Ok(quote!(Some(#text)));
        }
        let (value, ty) = self.borrowed_operand(operand)?;
        Ok(match ty {
            RustType::String => quote!(Some(&#value)),
            RustType::Optional(RustType::String) => quote!(#value.as_deref()),
            RustType::None => expr::discard(&value, quote!(None)),
            _ => {
                let value =
                    self.converted((value, ty), RustType::String.optional(), operand.start())?;
                quote!(#value.as_deref())
            }
        })
    }
}
