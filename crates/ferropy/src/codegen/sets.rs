//! Sets and frozensets: displays, methods, operators and comparisons.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{CmpOp, Expr, ExprAttribute, ExprSet, Operator};
use ruff_text_size::{Ranged, TextRange};

use super::expr::{Typed, unbox};
use super::{Emitter, Unsupported, stmt};
use crate::rust_type::RustType;

// The set operation an operator performs, with whether it takes the
// release for its error messages.
fn operation(op: Operator) -> Option<(&'static str, bool)> {
    Some(match op {
        Operator::BitOr => ("union", true),
        Operator::BitAnd => ("intersection", false),
        Operator::Sub => ("difference", true),
        Operator::BitXor => ("symmetric_difference", true),
        _ => return None,
    })
}

/// Combine two sets or frozensets with `|`, `&`, `-` or `^`. The result has
/// the left operand's type.
pub(super) fn binary(left: &TokenStream, op: Operator, right: &TokenStream) -> Option<TokenStream> {
    let (method, python) = operation(op)?;
    Some(call(left, method, python, op == Operator::BitXor, right))
}

/// Update a set in place with `|=`, `&=`, `-=` or `^=`, producing the set.
pub(super) fn augmented(
    left: &TokenStream,
    op: Operator,
    right: &TokenStream,
) -> Option<TokenStream> {
    let (method, python) = operation(op)?;
    let method = format!("{method}_update");
    let method = if op == Operator::BitOr {
        "update"
    } else {
        &method
    };
    let update = call(&quote!(set), method, python, op == Operator::BitXor, right);
    Some(quote!({ let set = #left; #update; set }))
}

fn call(
    receiver: &TokenStream,
    method: &str,
    python: bool,
    single: bool,
    other: &TokenStream,
) -> TokenStream {
    let method = format_ident!("{method}");
    let other = stmt::ungroup(other.clone());
    let other = if single {
        quote!(Source::from(#other))
    } else {
        quote!(vec![Source::from(#other)])
    };
    let python = python.then(|| quote!(, PYTHON));
    quote!(#receiver.#method(#other #python)?)
}

impl Emitter<'_, '_> {
    pub(super) fn set_display(&mut self, set: &ExprSet) -> Result<TokenStream> {
        let elements = self.elements(&set.elts)?;
        Ok(quote!(PySet::from_values(#elements, PYTHON)?))
    }

    /// An iterable that a set constructor or method consumes.
    pub(super) fn source(&mut self, expr: &Expr) -> Result<TokenStream> {
        if let Expr::Generator(generator) = expr {
            let items = self.generator_items(generator)?;
            return Ok(quote!(Source::fallible(#items)));
        }
        let value = self.expr(expr)?;
        typed_source(value, expr.range(), Some(self.python_type(expr)))
    }

    fn sources(&mut self, args: &[Expr]) -> Result<TokenStream> {
        let mut sources = Vec::new();
        for arg in args {
            sources.push(self.source(arg)?);
        }
        Ok(quote!(vec![#(#sources),*]))
    }

    pub(super) fn set_method(
        &mut self,
        attr: &ExprAttribute,
        args: &[Expr],
        receiver: RustType,
        inferred: RustType,
    ) -> Result<Typed> {
        let name = attr.attr.as_str();
        let (value, _) = self.borrowed(&attr.value)?;
        let method = format_ident!(
            "{}",
            match name {
                "issubset" => "is_subset",
                "issuperset" => "is_superset",
                "isdisjoint" => "is_disjoint",
                _ => name,
            }
        );
        let frozen = receiver == RustType::FrozenSet;
        Ok(match (name, args) {
            ("union" | "difference", _) => {
                let sources = self.sources(args)?;
                (quote!(#value.#method(#sources, PYTHON)?), receiver)
            }
            ("intersection", _) => {
                let sources = self.sources(args)?;
                (quote!(#value.#method(#sources)?), receiver)
            }
            ("symmetric_difference", [other]) => {
                let other = self.source(other)?;
                (quote!(#value.#method(#other, PYTHON)?), receiver)
            }
            ("issubset" | "issuperset" | "isdisjoint", [other]) => {
                let other = self.source(other)?;
                (quote!(#value.#method(#other, PYTHON)?), RustType::Bool)
            }
            ("copy", []) => (quote!(#value.copy()), receiver),
            ("add", [item]) if !frozen => {
                let item = self.boxed(item)?;
                (quote!(#value.add(#item, PYTHON)?), RustType::None)
            }
            ("update" | "difference_update", _) if !frozen => {
                let sources = self.sources(args)?;
                (quote!(#value.#method(#sources, PYTHON)?), RustType::None)
            }
            ("intersection_update", _) if !frozen => {
                let sources = self.sources(args)?;
                (quote!(#value.#method(#sources)?), RustType::None)
            }
            ("symmetric_difference_update", [other]) if !frozen => {
                let other = self.source(other)?;
                (quote!(#value.#method(#other, PYTHON)?), RustType::None)
            }
            ("discard" | "remove", [item]) if !frozen => {
                let item = self.boxed(item)?;
                (quote!(#value.#method(&#item, PYTHON)?), RustType::None)
            }
            ("pop", []) if !frozen => unbox(quote!(#value.pop()?), inferred)?,
            ("clear", []) if !frozen => (quote!(#value.clear()), RustType::None),
            _ => {
                return Err(Unsupported::error(
                    attr,
                    "unsupported-operation",
                    format!("method `{name}` of `{}`", self.python_type(&attr.value)),
                    false,
                ));
            }
        })
    }

    /// Compare two sets or frozensets, where ordering tests for subsets.
    pub(super) fn set_comparison(
        &mut self,
        op: CmpOp,
        left: &Expr,
        right: &Expr,
    ) -> Result<TokenStream> {
        let (a, _) = self.borrowed(left)?;
        let (b, _) = self.expr(right)?;
        let b = stmt::ungroup(b);
        Ok(match op {
            CmpOp::Eq => quote!(#a.equals(&Source::from(#b))),
            CmpOp::NotEq => quote!((!#a.equals(&Source::from(#b)))),
            CmpOp::Lt => quote!(#a.less(&Source::from(#b))),
            CmpOp::Gt => quote!(#a.greater(&Source::from(#b))),
            CmpOp::LtE => quote!(#a.is_subset(Source::from(#b), PYTHON)?),
            CmpOp::GtE => quote!(#a.is_superset(Source::from(#b), PYTHON)?),
            _ => unreachable!("only equality and ordering compare sets"),
        })
    }
}

// The source of an evaluated iterable at `node`, whose Python type is
// `python` when known.
pub(super) fn typed_source(
    (code, ty): Typed,
    node: TextRange,
    python: Option<String>,
) -> Result<TokenStream> {
    let code = stmt::ungroup(code);
    match ty {
        RustType::Set | RustType::FrozenSet | RustType::Dict => Ok(quote!(Source::from(#code))),
        RustType::List | RustType::Tuple => Ok(quote!(Source::values(#code))),
        RustType::Generator => Ok(quote!(Source::fallible(#code))),
        RustType::Iterable => Ok(quote!(Source::fallible(#code.iter()))),
        RustType::String => Ok(quote!(Source::values(
            rt::strings::characters(#code).map(Value::from)
        ))),
        _ => Err(Unsupported::error(
            &node,
            "unsupported-operation",
            python.map_or_else(
                || "iterating over a value whose type is not proven".to_owned(),
                |python| format!("iterating over a value of type `{python}`"),
            ),
            false,
        )),
    }
}
