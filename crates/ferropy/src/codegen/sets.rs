//! Sets and frozensets: displays, methods, operators and comparisons.

use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{CmpOp, Expr, ExprAttribute, ExprSet, Operator};
use ruff_text_size::{Ranged, TextRange};

use super::expr::{self, Typed, unbox};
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

    /// An iterable that a set constructor or method consumes.
    pub(super) fn source(&mut self, expr: &Expr) -> Result<TokenStream> {
        if let Expr::Generator(generator) = expr {
            let items = self.generator_items(generator)?;
            return Ok(quote!(Source::fallible(#items)));
        }
        let value = self.iterable_value(expr)?;
        let value = expr::started(value, self.shared.next_method);
        typed_source(value, expr.range(), Some(self.python_type(expr)))
    }

    // The value of an iterable expression, before its pass starts.
    pub(super) fn iterable_value(&mut self, expr: &Expr) -> Result<Typed> {
        // A `range` and a dict view have no type of their own. A dict that a
        // call returns has one, and set methods look its keys up.
        if self.ty(expr).is_ok() {
            self.expr(expr)
        } else {
            self.iterable(expr)
        }
    }

    fn sources(&mut self, args: &[Expr]) -> Result<TokenStream> {
        let mut sources = Vec::new();
        for arg in args {
            sources.push(self.source(arg)?);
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
            ("union" | "difference" | "intersection", _) => {
                let sources = self.sources(args)?;
                (consumed(&quote!(#value.#method(#sources)?)), receiver)
            }
            ("symmetric_difference", [other]) => {
                let other = self.source(other)?;
                (quote!(#value.#method(#other)?), receiver)
            }
            ("issubset" | "issuperset" | "isdisjoint", [other]) => {
                let other = self.source(other)?;
                (quote!(#value.#method(#other)?), RustType::Bool)
            }
            ("copy", []) => (quote!(#value.copy()), receiver),
            ("add", [item]) if !frozen => {
                let item = self.boxed(item)?;
                (quote!(#value.add(#item)?), RustType::None)
            }
            ("update" | "difference_update" | "intersection_update", _) if !frozen => {
                let sources = self.sources(args)?;
                (consumed(&quote!(#value.#method(#sources)?)), RustType::None)
            }
            ("symmetric_difference_update", [other]) if !frozen => {
                let other = self.source(other)?;
                (quote!(#value.#method(#other)?), RustType::None)
            }
            ("discard", [item]) if !frozen => {
                let item = self.boxed(item)?;
                (quote!(#value.discard(&#item)?), RustType::None)
            }
            ("remove", [item]) if !frozen => {
                let item = self.boxed(item)?;
                (quote!(#value.remove(&#item)?), RustType::None)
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

// The source of an evaluated iterable at `node`, whose Python type is
// `python` when known.
pub(super) fn typed_source(
    (code, ty): Typed,
    node: TextRange,
    python: Option<String>,
) -> Result<TokenStream> {
    let code = stmt::ungroup(code);
    match ty {
        RustType::Set
        | RustType::FrozenSet
        | RustType::Dict
        | RustType::List
        | RustType::Tuple
        | RustType::Iterable => Ok(quote!(Source::from(#code))),
        RustType::Value => Ok(quote!(Source::from_value(#code)?)),
        RustType::Generator => Ok(quote!(Source::fallible(#code))),
        RustType::Object(_) => {
            let value = expr::boxed((code, ty));
            Ok(quote!(Source::fallible(rt::object::iterate(#value)?)))
        }
        RustType::String => Ok(quote!(Source::values(
            rt::strings::characters(#code).map(Value::from)
        ))),
        RustType::Bytes => Ok(quote!(Source::values(#code.integers().map(Value::from)))),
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
