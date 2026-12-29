//! `bytes`: the constructor, methods, and the encoding of `str`.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprAttribute, ExprCall, Keyword};
use ruff_text_size::Ranged;
use ty_python_semantic::SemanticModel;

use super::expr::{self, Typed};
use super::{Emitter, Unsupported, operands::Operand};
use crate::analysis;
use crate::rust_type::RustType;

/// The parameters that a call can name of `bytes`, for `None`, or of a method
/// of `receiver`. ty reports the names that only take a positional argument.
pub(crate) fn parameters(
    receiver: Option<RustType>,
    method: &str,
) -> Option<&'static [&'static str]> {
    Some(match (receiver, method) {
        (None, "bytes") => &["source", "encoding", "errors"],
        (Some(RustType::Bytes), "decode") | (Some(RustType::String), "encode") => {
            &["encoding", "errors"]
        }
        (Some(RustType::Bytes), "split" | "rsplit") => &["sep", "maxsplit"],
        (Some(RustType::Bytes), "splitlines") => &["keepends"],
        (Some(RustType::Bytes), "expandtabs") => &["tabsize"],
        (Some(RustType::Bytes), "hex") => &["sep", "bytes_per_sep"],
        (Some(RustType::Bytes), "translate") => &["table", "delete"],
        (Some(RustType::Bytes), "replace") => &["old", "new", "count"],
        _ => return None,
    })
}

/// Report whether [`Emitter::bytes_method_of`] emits method `name` of a value
/// of type `receiver`.
pub(super) fn method(receiver: RustType, name: &str) -> bool {
    receiver == RustType::Bytes || (receiver, name) == (RustType::String, "encode")
}

/// Report whether `callee` is a method that `bytes` itself provides.
pub(crate) fn class_method(model: &SemanticModel, callee: &Expr) -> bool {
    callee.as_attribute_expr().is_some_and(|attr| {
        matches!(attr.attr.as_str(), "fromhex" | "maketrans")
            && analysis::builtin(model, &attr.value, "bytes")
    })
}

// The arguments of a call, by the position of the parameter each fills.
struct Arguments<'e> {
    slots: Vec<Option<Operand<'e>>>,
    // The statements that evaluate the receiver and the arguments first,
    // where a call names its arguments out of order.
    setup: TokenStream,
}

impl<'e> Arguments<'e> {
    fn get(&self, index: usize) -> Option<&Operand<'e>> {
        self.slots.get(index)?.as_ref()
    }
}

impl Emitter<'_, '_> {
    // Emit `bytes.fromhex` or `bytes.maketrans`.
    pub(super) fn bytes_class_method(
        &mut self,
        attr: &ExprAttribute,
        args: &[Expr],
    ) -> Result<Typed> {
        let code = match (attr.attr.as_str(), args) {
            ("fromhex", [text]) => {
                let (text, ty) = self.borrowed(text)?;
                if !matches!(ty, RustType::String | RustType::Bytes) {
                    let python = self.python_type(&args[0]);
                    let construct = format!("`bytes.fromhex` of `{python}`");
                    return Err(unsupported(&args[0], construct));
                }
                quote!(PyBytes::from_hex(&#text)?)
            }
            ("maketrans", [from, to]) => {
                let from = self.bytes_operand(&Operand::Expr(from))?;
                let to = self.bytes_operand(&Operand::Expr(to))?;
                quote!(PyBytes::maketrans(&#from, &#to)?)
            }
            _ => bail!("{}: invalid call", self.location(attr.start())),
        };
        Ok((code, RustType::Bytes))
    }

    // Emit `bytes(...)`.
    pub(super) fn bytes_constructor(
        &mut self,
        node: &impl Ranged,
        args: Vec<Operand>,
        keywords: &[Keyword],
    ) -> Result<Typed> {
        let names = parameters(None, "bytes").unwrap_or_default();
        let arguments = self.arguments(names, args, keywords, None)?;
        let Some(source) = arguments.get(0) else {
            return Ok((quote!(PyBytes::default()), RustType::Bytes));
        };
        // A `range` or a dict view has no type of its own.
        let code = match self.operand_type(source).ok() {
            Some(RustType::String) => {
                let text = self.string_operand(source)?;
                let encoding = encoding(node, arguments.get(1))?;
                let errors = errors(node, arguments.get(2))?;
                quote!(PyBytes::encode(&#text, #encoding, #errors)?)
            }
            Some(RustType::Bytes) => self.value_operand(source)?.0,
            Some(RustType::Bool | RustType::Int) => {
                let count = self.index_operand(source)?;
                quote!(PyBytes::zeros(#count)?)
            }
            Some(RustType::Number | RustType::Value | RustType::Union(_)) => {
                let value = self.boxed_operand(source)?;
                quote!(PyBytes::from_value(#value)?)
            }
            _ => {
                let source = self.source_operand(source)?;
                quote!(PyBytes::from_source(#source)?)
            }
        };
        Ok((sequenced(&arguments.setup, code), RustType::Bytes))
    }

    // Emit a call of a method of `bytes`, or of `str.encode`.
    pub(super) fn bytes_method(&mut self, call: &ExprCall, attr: &ExprAttribute) -> Result<Typed> {
        let (receiver, ty) = self.borrowed(&attr.value)?;
        let args = call.arguments.args.iter().map(Operand::Expr).collect();
        let python = self.python_type(&attr.value);
        self.bytes_method_of(
            attr,
            (receiver, ty),
            &python,
            &attr.attr,
            args,
            &call.arguments.keywords,
        )
    }

    // Emit method `name` of a receiver whose Python type is `python`.
    pub(super) fn bytes_method_of(
        &mut self,
        node: &impl Ranged,
        (mut value, ty): Typed,
        python: &str,
        name: &str,
        args: Vec<Operand>,
        keywords: &[Keyword],
    ) -> Result<Typed> {
        let names = parameters(Some(ty), name).unwrap_or_default();
        let count = args.len() + keywords.len();
        let arguments = self.arguments(names, args, keywords, Some(&mut value))?;
        let first = arguments.get(0);
        let typed = match (ty, name) {
            (RustType::String, "encode") => {
                let encoding = encoding(node, first)?;
                let errors = errors(node, arguments.get(1))?;
                let code = quote!(PyBytes::encode(&#value, #encoding, #errors)?);
                Some((code, RustType::Bytes))
            }
            (RustType::Bytes, "decode") => {
                let encoding = encoding(node, first)?;
                let errors = errors(node, arguments.get(1))?;
                let code = quote!(#value.decode(#encoding, #errors)?);
                Some((code, RustType::String))
            }
            (RustType::Bytes, _) => match self.bytes_search(&value, name, &arguments)? {
                Some(typed) => Some(typed),
                None => match self.bytes_split(&value, name, &arguments)? {
                    Some(typed) => Some(typed),
                    None => self.bytes_change(&value, name, &arguments)?,
                },
            },
            _ => None,
        };
        let Some((code, ty)) = typed else {
            let construct = if count == 0 || names.is_empty() {
                format!("method `{name}` of `{python}`")
            } else {
                format!("method `{name}` of `{python}` with these arguments")
            };
            return Err(unsupported(node, construct));
        };
        Ok((sequenced(&arguments.setup, code), ty))
    }

    // Emit a method that inspects or searches `bytes`.
    fn bytes_search(
        &mut self,
        value: &TokenStream,
        name: &str,
        arguments: &Arguments,
    ) -> Result<Option<Typed>> {
        let method = format_ident!("{name}");
        let first = arguments.get(0);
        Ok(Some(match (name, first) {
            (
                "isalnum" | "isalpha" | "isascii" | "isdigit" | "isspace" | "islower" | "isupper"
                | "istitle",
                None,
            ) => (quote!(#value.#method()), RustType::Bool),
            (
                "find" | "rfind" | "index" | "rindex" | "count" | "startswith" | "endswith",
                Some(part),
            ) => {
                let part = self.boxed_operand(part)?;
                let bounds = [arguments.get(1), arguments.get(2)]
                    .into_iter()
                    .map(|bound| match bound {
                        Some(bound) => self.expected_operand(bound, RustType::Int.optional()),
                        None => Ok(quote!(None)),
                    })
                    .collect::<Result<Vec<_>>>()?;
                let ty = if name.ends_with("with") {
                    RustType::Bool
                } else {
                    RustType::Int
                };
                let within = quote!(rt::Slice::new(#(#bounds,)* None)?);
                (quote!(#value.#method(&#part, #within)?), ty)
            }
            _ => return Ok(None),
        }))
    }

    // Emit a method that splits, strips or joins `bytes`.
    fn bytes_split(
        &mut self,
        value: &TokenStream,
        name: &str,
        arguments: &Arguments,
    ) -> Result<Option<Typed>> {
        let method = format_ident!("{name}");
        let first = arguments.get(0);
        Ok(Some(match (name, first) {
            ("strip" | "lstrip" | "rstrip", _) => {
                let characters = self.optional_bytes(first)?;
                (quote!(#value.#method(#characters)), RustType::Bytes)
            }
            ("split" | "rsplit", _) => {
                let separator = self.optional_bytes(first)?;
                let limit = self.count_operand(arguments.get(1), -1)?;
                (quote!(#value.#method(#separator, #limit)?), RustType::List)
            }
            ("splitlines", _) => {
                let keep = if let Some(keep) = first {
                    self.expected_operand(keep, RustType::Bool)?
                } else {
                    quote!(false)
                };
                (quote!(#value.splitlines(#keep)), RustType::List)
            }
            ("partition" | "rpartition", Some(separator)) => {
                let separator = self.bytes_operand(separator)?;
                (quote!(#value.#method(&#separator)?), RustType::Tuple)
            }
            ("join", Some(parts)) => {
                let parts = self.source_operand(parts)?;
                (quote!(#value.join(#parts)?), RustType::Bytes)
            }
            _ => return Ok(None),
        }))
    }

    // Emit any other method, which makes new `bytes` or text.
    fn bytes_change(
        &mut self,
        value: &TokenStream,
        name: &str,
        arguments: &Arguments,
    ) -> Result<Option<Typed>> {
        let method = format_ident!("{name}");
        let first = arguments.get(0);
        Ok(Some(match (name, first) {
            ("upper" | "lower" | "swapcase" | "capitalize" | "title", None) => {
                (quote!(#value.#method()), RustType::Bytes)
            }
            ("removeprefix" | "removesuffix", Some(affix)) => {
                let affix = self.bytes_operand(affix)?;
                (quote!(#value.#method(&#affix)), RustType::Bytes)
            }
            ("replace", Some(old)) if let Some(new) = arguments.get(1) => {
                let (old, new) = (self.bytes_operand(old)?, self.bytes_operand(new)?);
                let limit = self.count_operand(arguments.get(2), -1)?;
                let code = quote!(#value.replace(&#old, &#new, #limit)?);
                (code, RustType::Bytes)
            }
            ("center" | "ljust" | "rjust", Some(width)) => {
                let width = self.index_operand(width)?;
                let fill = if let Some(fill) = arguments.get(1) {
                    self.bytes_operand(fill)?
                } else {
                    quote!(PyBytes::new(b" "))
                };
                (quote!(#value.#method(#width, &#fill)?), RustType::Bytes)
            }
            ("zfill", Some(width)) => {
                let width = self.index_operand(width)?;
                (quote!(#value.zfill(#width)?), RustType::Bytes)
            }
            ("expandtabs", _) => {
                let size = self.count_operand(first, 8)?;
                (quote!(#value.expandtabs(#size)?), RustType::Bytes)
            }
            ("translate", Some(_)) => {
                let table = self.optional_bytes(first)?;
                let delete = if let Some(delete) = arguments.get(1) {
                    self.bytes_operand(delete)?
                } else {
                    quote!(PyBytes::default())
                };
                let code = quote!(#value.translate(#table, &#delete)?);
                (code, RustType::Bytes)
            }
            ("hex", _) => {
                let separator = if let Some(separator) = first {
                    let separator = self.boxed_operand(separator)?;
                    quote!(Some(&#separator))
                } else {
                    quote!(None)
                };
                let group = self.count_operand(arguments.get(1), 1)?;
                (quote!(#value.hex(#separator, #group)?), RustType::String)
            }
            _ => return Ok(None),
        }))
    }

    // Match a call's arguments to the parameters. Python evaluates them, and
    // `receiver` before them, in the order the call has them. An object is an
    // integer argument, which its `__index__` gives once all are evaluated.
    fn arguments<'e>(
        &mut self,
        names: &[&str],
        args: Vec<Operand<'e>>,
        keywords: &'e [Keyword],
        receiver: Option<&mut TokenStream>,
    ) -> Result<Arguments<'e>> {
        let mut given = args.into_iter().enumerate().collect::<Vec<_>>();
        for keyword in keywords {
            let index = names
                .iter()
                .position(|&name| keyword.arg.as_deref() == Some(name));
            let Some(index) = index else {
                bail!("{}: keyword argument", self.location(keyword.start()));
            };
            given.push((index, Operand::Expr(&keyword.value)));
        }
        let mut setup = TokenStream::new();
        let mut objects = Vec::new();
        for (index, operand) in &given {
            if matches!(self.operand_type(operand), Ok(ty) if self.has_index(ty)) {
                objects.push(*index);
            }
        }
        if !objects.is_empty() || !given.is_sorted_by_key(|&(index, _)| index) {
            if let Some(receiver) = receiver {
                setup.extend(quote!(let receiver = &#receiver;));
                *receiver = quote!(receiver);
            }
            for (index, operand) in &mut given {
                // An encoding must stay a literal.
                if let Operand::Expr(expr) = *operand
                    && !expr.is_literal_expr()
                {
                    let (code, ty) = self.expr(expr)?;
                    let id = format_ident!("argument{index}");
                    setup.extend(quote!(let #id = #code;));
                    *operand = Operand::Held((quote!(#id), ty), expr);
                }
            }
        }
        let count = given.iter().map(|&(index, _)| index + 1).max();
        let mut slots = Vec::new();
        slots.resize_with(count.unwrap_or(0), || None);
        for (index, operand) in given {
            slots[index] = Some(operand);
        }
        // `CPython` converts the bounds of a search before the byte to find,
        // and no other call takes two integers.
        objects.sort_by_key(|&index| (index == 0, index));
        for index in objects {
            if let Some(operand) = &mut slots[index]
                && let range = operand.range()
                && let Operand::Held(value, _) | Operand::Value(value, _) = operand
            {
                let id = format_ident!("argument{index}");
                let code = self.object_index(range, value.clone())?;
                setup.extend(quote!(let #id = #code;));
                *value = (quote!(#id), RustType::Int);
            }
        }
        Ok(Arguments { slots, setup })
    }

    fn bytes_operand(&mut self, operand: &Operand) -> Result<TokenStream> {
        let (value, ty) = self.borrowed_operand(operand)?;
        match ty {
            RustType::Bytes => Ok(value),
            RustType::Value | RustType::Union(_) => Ok(expr::unbox(value, RustType::Bytes)?.0),
            _ => bail!("{}: expected bytes", self.location(operand.start())),
        }
    }

    // An argument that is `None` where the call leaves it out.
    fn optional_bytes(&mut self, operand: Option<&Operand>) -> Result<TokenStream> {
        let Some(operand) = operand else {
            return Ok(quote!(None));
        };
        let (value, ty) = self.borrowed_operand(operand)?;
        Ok(match ty {
            RustType::Bytes => quote!(Some(&#value)),
            RustType::Optional(RustType::Bytes) => quote!(#value.as_ref()),
            RustType::None => expr::discard(&value, quote!(None)),
            _ => bail!("{}: expected bytes", self.location(operand.start())),
        })
    }

    fn count_operand(&mut self, operand: Option<&Operand>, default: i64) -> Result<TokenStream> {
        match operand {
            Some(operand) => self.index_operand(operand),
            None => Ok(quote!(&PyInt::from(#default))),
        }
    }
}

// The runtime has few encodings, so the code must show which one it
// uses. `CPython` ignores case and treats `-` and `_` alike.
fn encoding(node: &impl Ranged, operand: Option<&Operand>) -> Result<TokenStream> {
    let Some(name) = literal(node, operand, "encoding")? else {
        return Ok(quote!(rt::Encoding::Utf8));
    };
    let encoding = match name.to_ascii_lowercase().replace(['-', ' '], "_").as_str() {
        "utf_8" | "utf8" | "u8" | "utf" => "Utf8",
        "ascii" | "us_ascii" | "646" => "Ascii",
        "latin_1" | "latin1" | "latin" | "l1" | "iso_8859_1" | "iso8859_1" | "8859" => "Latin1",
        _ => return Err(unsupported(node, format!("encoding `{name}`"))),
    };
    let encoding = format_ident!("{encoding}");
    Ok(quote!(rt::Encoding::#encoding))
}

fn errors(node: &impl Ranged, operand: Option<&Operand>) -> Result<TokenStream> {
    let errors = match literal(node, operand, "errors")? {
        None | Some("strict") => "Strict",
        Some("ignore") => "Ignore",
        Some("replace") => "Replace",
        Some("backslashreplace") => "BackslashReplace",
        Some("xmlcharrefreplace") => "XmlCharRefReplace",
        Some(name) => return Err(unsupported(node, format!("error handler `{name}`"))),
    };
    let errors = format_ident!("{errors}");
    Ok(quote!(rt::Errors::#errors))
}

fn literal<'e>(
    node: &impl Ranged,
    operand: Option<&Operand<'e>>,
    parameter: &str,
) -> Result<Option<&'e str>> {
    match operand {
        None => Ok(None),
        Some(Operand::Expr(Expr::StringLiteral(literal))) => Ok(Some(literal.value.to_str())),
        Some(_) => Err(unsupported(
            node,
            format!("an `{parameter}` argument that is not a string literal"),
        )),
    }
}

fn unsupported(node: &impl Ranged, construct: String) -> anyhow::Error {
    Unsupported::error(node, "unsupported-operation", construct, false)
}

fn sequenced(setup: &TokenStream, code: TokenStream) -> TokenStream {
    if setup.is_empty() {
        code
    } else {
        quote!({ #setup #code })
    }
}
