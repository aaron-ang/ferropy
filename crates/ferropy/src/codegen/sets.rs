//! Sets and frozensets: displays, methods, operators and comparisons.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{CmpOp, ExprAttribute, ExprSet, Operator};
use ruff_text_size::Ranged;

use super::expr::{Typed, unbox};
use super::{Emitter, Unsupported, operands::Operand, stmt};
use crate::rust_type::RustType;

// The set operation an operator performs.
fn operation(op: Operator) -> Option<&'static str> {
    Some(match op {
        Operator::BitOr => "union",
        Operator::BitAnd => "intersection",
        Operator::Sub => "difference",
        Operator::BitXor => "symmetric_difference",
        _ => return None,
    })
}

/// Combine two sets or frozensets with `|`, `&`, `-` or `^`. The result has
/// the left operand's type.
pub(super) fn binary(left: &TokenStream, op: Operator, right: &TokenStream) -> Option<TokenStream> {
    let method = operation(op)?;
    Some(call(left, method, op == Operator::BitXor, right))
}

/// Update a set in place with `|=`, `&=`, `-=` or `^=`, producing the set.
pub(super) fn augmented(
    left: &TokenStream,
    op: Operator,
    right: &TokenStream,
) -> Option<TokenStream> {
    let method = operation(op)?;
    let method = format!("{method}_update");
    let method = if op == Operator::BitOr {
        "update"
    } else {
        &method
    };
    let update = call(&quote!(set), method, op == Operator::BitXor, right);
    Some(quote!({ let set = #left; #update; set }))
}

fn call(receiver: &TokenStream, method: &str, single: bool, other: &TokenStream) -> TokenStream {
    let method = format_ident!("{method}");
    let other = stmt::ungroup(other.clone());
    let other = if single {
        quote!(Source::from(#other))
    } else {
        quote!(&mut [Source::from(#other)])
    };
    quote!(#receiver.#method(#other)?)
}

// Release the operands of `call` before the rest of the expression runs, since
// an object among them can have a `__del__`.
fn consumed(call: &TokenStream) -> TokenStream {
    quote!({ let result = #call; result })
}

impl Emitter<'_, '_> {
    pub(super) fn set_display(&mut self, set: &ExprSet) -> Result<TokenStream> {
        let elements = self.elements(&set.elts)?;
        Ok(quote!(PySet::from_values(#elements)?))
    }

    fn sources(&mut self, args: &[Operand]) -> Result<TokenStream> {
        let mut sources = Vec::new();
        for arg in args {
            sources.push(self.source_operand(arg)?);
        }
        Ok(quote!(&mut [#(#sources),*]))
    }

    // Emit a call of `set` or `frozenset`.
    pub(super) fn set_constructor(
        &mut self,
        node: &impl Ranged,
        name: &str,
        args: &[Operand],
    ) -> Result<Typed> {
        Ok(match (name, args) {
            ("set", []) => (quote!(PySet::new()), RustType::Set),
            ("set", [arg]) => {
                let source = self.source_operand(arg)?;
                (quote!(PySet::from_source(#source)?), RustType::Set)
            }
            ("frozenset", []) => (quote!(PyFrozenSet::default()), RustType::FrozenSet),
            ("frozenset", [arg]) => {
                let source = self.source_operand(arg)?;
                (
                    quote!(PyFrozenSet::from_source(#source)?),
                    RustType::FrozenSet,
                )
            }
            _ => bail!("{}: unsupported {name} call", self.location(node.start())),
        })
    }

    pub(super) fn set_method(
        &mut self,
        attr: &ExprAttribute,
        args: &[Operand],
        inferred: RustType,
    ) -> Result<Typed> {
        let receiver = self.borrowed(&attr.value)?;
        let python = self.python_type(&attr.value);
        self.set_method_of(attr, receiver, &python, &attr.attr, args, inferred)
    }

    /// Emit method `name` of a set whose Python type is `python`.
    pub(super) fn set_method_of(
        &mut self,
        node: &impl Ranged,
        (value, receiver): Typed,
        python: &str,
        name: &str,
        args: &[Operand],
        inferred: RustType,
    ) -> Result<Typed> {
        if variadic(receiver, name) {
            let sources = self.sources(args)?;
            return Ok(from_sources((value, receiver), name, &sources));
        }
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
            ("symmetric_difference", [other]) => {
                let other = self.source_operand(other)?;
                (quote!(#value.#method(#other)?), receiver)
            }
            ("issubset" | "issuperset" | "isdisjoint", [other]) => {
                let other = self.source_operand(other)?;
                (quote!(#value.#method(#other)?), RustType::Bool)
            }
            ("copy", []) => (quote!(#value.copy()), receiver),
            ("add", [item]) if !frozen => {
                let item = self.boxed_operand(item)?;
                (quote!(#value.add(#item)?), RustType::None)
            }
            ("symmetric_difference_update", [other]) if !frozen => {
                let other = self.source_operand(other)?;
                (quote!(#value.#method(#other)?), RustType::None)
            }
            ("discard", [item]) if !frozen => {
                let item = self.boxed_operand(item)?;
                (quote!(#value.discard(&#item)?), RustType::None)
            }
            ("remove", [item]) if !frozen => {
                let item = self.boxed_operand(item)?;
                (quote!(#value.remove(&#item)?), RustType::None)
            }
            ("pop", []) if !frozen => unbox(quote!(#value.pop()?), inferred)?,
            ("clear", []) if !frozen => (quote!(#value.clear()), RustType::None),
            _ => {
                return Err(Unsupported::operation(
                    node,
                    format!("method `{name}` of `{python}`"),
                ));
            }
        })
    }

    /// Compare two sets or frozensets, where ordering tests for subsets.
    pub(super) fn set_comparison(
        &mut self,
        op: CmpOp,
        left: &Operand,
        right: &Operand,
    ) -> Result<TokenStream> {
        let (a, _) = self.borrowed_operand(left)?;
        let (b, _) = self.value_operand(right)?;
        let b = stmt::ungroup(b);
        Ok(match op {
            CmpOp::Eq => quote!(#a.equals(&Source::from(#b))?),
            CmpOp::NotEq => quote!((!#a.equals(&Source::from(#b))?)),
            CmpOp::Lt => quote!(#a.less(&Source::from(#b))?),
            CmpOp::Gt => quote!(#a.greater(&Source::from(#b))?),
            CmpOp::LtE => quote!(#a.is_subset(Source::from(#b))?),
            CmpOp::GtE => quote!(#a.is_superset(Source::from(#b))?),
            _ => unreachable!("only equality and ordering compare sets"),
        })
    }
}

/// Report whether the method `name` of a set takes any number of iterables.
pub(super) fn variadic(receiver: RustType, name: &str) -> bool {
    match name {
        "union" | "difference" | "intersection" => receiver.is_set(),
        "update" | "difference_update" | "intersection_update" => receiver == RustType::Set,
        _ => false,
    }
}

/// Emit a method that takes any number of iterables, whose sources the slice
/// `sources` holds.
pub(super) fn from_sources((value, receiver): Typed, name: &str, sources: &TokenStream) -> Typed {
    let method = format_ident!("{name}");
    let returns = if name.ends_with("update") {
        RustType::None
    } else {
        receiver
    };
    (consumed(&quote!(#value.#method(#sources)?)), returns)
}
