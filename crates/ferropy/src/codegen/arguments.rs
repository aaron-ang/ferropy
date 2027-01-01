//! The arguments of builtin methods, matched to their parameters in the order
//! Python evaluates them.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::Keyword;
use ruff_text_size::Ranged;

use super::{Emitter, operands::Operand, sequence::Sequence};
use crate::rust_type::RustType;

/// The parameters that a call can name of `bytes`, for `None`, or of a method
/// of `receiver`. ty reports the names that only take a positional argument.
pub(crate) fn parameters(
    receiver: Option<RustType>,
    method: &str,
) -> Option<&'static [&'static str]> {
    Some(match (receiver, method) {
        (None, "bytes") => &["source", "encoding", "errors"],
        (None, "pow") => &["base", "exp", "mod"],
        (None, "round") => &["number", "ndigits"],
        (Some(RustType::Bytes), "decode") | (Some(RustType::String), "encode") => {
            &["encoding", "errors"]
        }
        (Some(RustType::Bytes | RustType::String), "split" | "rsplit") => &["sep", "maxsplit"],
        (Some(RustType::Bytes | RustType::String), "splitlines") => &["keepends"],
        (Some(RustType::Bytes | RustType::String), "expandtabs") => &["tabsize"],
        (Some(RustType::Bytes), "hex") => &["sep", "bytes_per_sep"],
        (Some(RustType::Bytes), "translate") => &["table", "delete"],
        (Some(RustType::Bytes | RustType::String), "replace") => &["old", "new", "count"],
        (
            Some(RustType::String),
            "find" | "rfind" | "index" | "rindex" | "count" | "startswith" | "endswith"
            | "partition" | "rpartition" | "strip" | "lstrip" | "rstrip" | "join" | "removeprefix"
            | "removesuffix",
        ) => &[],
        _ => return None,
    })
}

// Whether the parameter at `index` of that call takes an integer, which an
// object gives through `__index__`.
fn takes_integer(receiver: Option<RustType>, method: &str, index: usize) -> bool {
    match (method, index) {
        ("find" | "rfind" | "index" | "rindex" | "count", 0) => receiver == Some(RustType::Bytes),
        ("center" | "expandtabs" | "ljust" | "rjust" | "zfill", 0)
        | ("hex" | "rsplit" | "split", 1)
        | ("replace", 2)
        | ("find" | "rfind" | "index" | "rindex" | "count" | "startswith" | "endswith", 1 | 2) => {
            true
        }
        _ => false,
    }
}

// Whether the parameter at `index` of `method` also takes `bytes` or an
// iterable, which the runtime tells from an integer in a tagged value.
fn takes_bytes(method: &str, index: usize) -> bool {
    index == 0
        && matches!(
            method,
            "bytes" | "find" | "rfind" | "index" | "rindex" | "count"
        )
}

// Whether the parameter at `index` of `method` is the bound of a search, which
// `None` leaves open.
fn takes_bound(method: &str, index: usize) -> bool {
    index > 0
        && matches!(
            method,
            "find" | "rfind" | "index" | "rindex" | "count" | "startswith" | "endswith"
        )
}

// The arguments of a call, by the position of the parameter each fills.
pub(super) struct Arguments<'e> {
    slots: Vec<Option<Operand<'e>>>,
    // The statements that evaluate the receiver and the arguments first,
    // where a call names its arguments out of order.
    pub(super) setup: Sequence,
}

impl<'e> Arguments<'e> {
    pub(super) fn get(&self, index: usize) -> Option<&Operand<'e>> {
        self.slots.get(index)?.as_ref()
    }
}

impl Emitter<'_, '_> {
    // Match a call's arguments to the parameters of `method`, as `parameters`
    // takes it. Python evaluates them, and `receiver` before them, in the
    // order the call has them. Once all are evaluated, the `__index__` of an
    // object gives an integer argument.
    pub(super) fn arguments<'e>(
        &mut self,
        ty: Option<RustType>,
        method: &str,
        args: Vec<Operand<'e>>,
        keywords: &'e [Keyword],
        receiver: Option<&mut TokenStream>,
    ) -> Result<Arguments<'e>> {
        let names = parameters(ty, method).unwrap_or_default();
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
        let mut setup = Sequence::default();
        let mut objects = Vec::new();
        for (index, operand) in &given {
            if takes_integer(ty, method, *index)
                && let Ok(ty) = self.operand_type(operand)
                && if takes_bytes(method, *index) {
                    self.has_index(ty)
                } else {
                    self.converts_index(ty)
                }
            {
                objects.push(*index);
            }
        }
        if !objects.is_empty() || !given.is_sorted_by_key(|&(index, _)| index) {
            if let Some(receiver) = receiver {
                *receiver = setup.bind("receiver", quote!(&#receiver));
            }
            for (index, operand) in &mut given {
                // An encoding must stay a literal.
                if let Operand::Expr(expr) = *operand
                    && !expr.is_literal_expr()
                {
                    let (code, ty) = self.expr(expr)?;
                    let held = setup.bind(&format!("argument{index}"), code);
                    *operand = Operand::Held((held, ty), expr);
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
                let (code, ty) = if takes_bound(method, index) {
                    let code = self.optional_index(range, value.clone())?;
                    (code, RustType::Int.optional())
                } else {
                    (self.object_index(range, value.clone())?, RustType::Int)
                };
                *value = (setup.bind(&format!("argument{index}"), code), ty);
            }
        }
        Ok(Arguments { slots, setup })
    }

    pub(super) fn count_operand(
        &mut self,
        operand: Option<&Operand>,
        default: i64,
    ) -> Result<TokenStream> {
        match operand {
            Some(operand) => self.index_operand(operand),
            None => Ok(quote!(&PyInt::from(#default))),
        }
    }
}
