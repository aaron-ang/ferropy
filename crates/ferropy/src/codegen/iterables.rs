//! The builtins that read every item of an iterable: `list`, `tuple`, `any`,
//! `all` and `sum`, and `math.prod`.

use anyhow::{Result, bail};
use proc_macro2::{Literal, TokenStream};
use quote::{format_ident, quote};
use ruff_python_ast::{Expr, ExprCall, Operator};
use ruff_text_size::Ranged;
use ty_python_semantic::types::Type;

use super::expr::{self, Typed};
use super::operands::Operand;
use super::operators::{self, Operation};
use super::{Emitter, Unsupported};
use crate::{
    analysis::{self, aliases::InferredType, dunder::Dunder},
    rust_type::{self, Class, RustType},
};

// A function that folds the items of an iterable into a start with an operator.
pub(super) struct Fold {
    name: &'static str,
    operator: Operator,
    // The start of a call that gives none.
    start: u8,
}

pub(super) const SUM: Fold = Fold {
    name: "sum",
    operator: Operator::Add,
    start: 0,
};

pub(super) const PROD: Fold = Fold {
    name: "math.prod",
    operator: Operator::Mult,
    start: 1,
};

impl Fold {
    // The call of the runtime that folds `source`, whose items are not objects
    // of the program, into the boxed `start`.
    fn call(&self, source: &TokenStream, start: &TokenStream) -> TokenStream {
        if self.operator == Operator::Mult {
            quote!(rt::math::prod(#source, Some(#start), PYTHON)?)
        } else {
            quote!(#source.sum(#start, PYTHON)?)
        }
    }
}

impl Emitter<'_, '_> {
    // Emit a call of `list`, `tuple`, `any` or `all`.
    pub(super) fn iterable_builtin(
        &mut self,
        node: &impl Ranged,
        name: &str,
        args: &[Operand],
    ) -> Result<Typed> {
        Ok(match (name, args) {
            ("list", []) => (quote!(PyList::new(Vec::new())), RustType::List),
            ("list", [arg]) => {
                let source = self.source_operand(arg)?;
                (quote!(PyList::from_source(#source)?), RustType::List)
            }
            ("tuple", []) => (quote!(PyTuple::new(Vec::new())), RustType::Tuple),
            ("any" | "all", [arg]) => {
                let source = self.source_operand(arg)?;
                let method = format_ident!("{name}");
                (quote!(#source.#method()?), RustType::Bool)
            }
            ("tuple", [arg]) => {
                let source = self.source_operand(arg)?;
                (quote!(PyTuple::from_source(#source)?), RustType::Tuple)
            }
            ("sum", [arg, start @ ..]) => self.sum_value(arg, start.first())?,
            _ => bail!("{}: unsupported {name} call", self.location(node.start())),
        })
    }

    // Emit a call of `sum` as a function value, whose items have no known
    // type. Without `__radd__`, the total keeps the kind of the start.
    fn sum_value(&mut self, iterable: &Operand, start: Option<&Operand>) -> Result<Typed> {
        let start = match start {
            Some(start) => self.value_operand(start)?,
            None => (quote!(PyInt::from(0)), RustType::Int),
        };
        let total = match start.1 {
            ty if ty.is_numeric() => RustType::Number,
            ty @ (RustType::List | RustType::Tuple | RustType::String | RustType::Bytes) => ty,
            _ => {
                return Err(Unsupported::operation(
                    &iterable.range(),
                    "`sum` as a function value with a start that is not a number, a list or a tuple",
                ));
            }
        };
        if self.defines(Dunder::RAdd) {
            return Err(Unsupported::operation(
                &iterable.range(),
                "`sum` as a function value in a program that defines `__radd__`",
            ));
        }
        let source = self.source_operand(iterable)?;
        let start = expr::boxed(start);
        fold_result(quote!(#source.sum(#start, PYTHON)?), total)
    }

    // Emit a call of the function that `fold` describes. Python evaluates the
    // iterable, then the start, and then calls `iter` on the iterable, so the
    // source is made last.
    pub(super) fn fold(&mut self, call: &ExprCall, fold: &Fold) -> Result<Typed> {
        let (iterable, start) = match (
            call.arguments.args.as_ref(),
            call.arguments.keywords.as_ref(),
        ) {
            ([iterable], []) => (iterable, None),
            ([iterable], [keyword]) if keyword.arg.as_deref() == Some("start") => {
                (iterable, Some(&keyword.value))
            }
            ([iterable, start], []) => (iterable, Some(start)),
            _ => bail!(
                "{}: unsupported {} call",
                self.location(call.start()),
                fold.name
            ),
        };
        let unsupported = || {
            Unsupported::operation(
                &call.range(),
                format!("`{}` of `{}` values", fold.name, self.python_type(call)),
            )
        };
        let Some(kinds) = self.fold_kinds(call) else {
            return Err(unsupported());
        };
        if kinds.iter().any(|ty| ty.receivers().is_some()) {
            // The result alone does not tell an item that is an `int` from the
            // default start, which ty adds to it for an empty iterable.
            if start.is_none() && self.item_type(iterable).receivers().is_none() {
                return Err(unsupported());
            }
            let mut rest = kinds;
            if start.is_none()
                && let Some(index) = rest.iter().position(|ty| *ty == RustType::Int)
            {
                rest.remove(index);
            }
            let classes = rest
                .into_iter()
                .map(|ty| match ty {
                    RustType::Object(class) => Some(class),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()
                .ok_or_else(unsupported)?;
            return self.fold_objects(call, fold, iterable, start, classes);
        }
        let start_type = match start {
            Some(start) => self.ty(start)?,
            None => RustType::Int,
        };
        let target = match kinds.as_slice() {
            [RustType::Int] if start_type == RustType::Int => RustType::Int,
            [RustType::F64] if start_type == RustType::F64 => RustType::F64,
            [RustType::Complex] if start_type == RustType::Complex => RustType::Complex,
            // A `str` or `bytes` start raises an error.
            &[ty @ (RustType::List | RustType::Tuple | RustType::String | RustType::Bytes)] => ty,
            _ if kinds.iter().all(|ty| {
                matches!(
                    ty,
                    RustType::Bool
                        | RustType::Int
                        | RustType::F64
                        | RustType::Complex
                        | RustType::Number
                )
            }) =>
            {
                RustType::Number
            }
            // A product of a sequence is a repeat of it, or the start.
            _ if fold.operator == Operator::Mult => RustType::Value,
            _ => return Err(unsupported()),
        };
        let (start_code, start_ty) = self.fold_start(fold, start)?;
        let (value, source) = self.iterable_source(iterable, &format_ident!("iterable"), false)?;
        let start_value = expr::boxed((quote!(start), start_ty));
        let total = fold.call(&source, &start_value);
        let (result, ty) = fold_result(quote!(total), target)?;
        Ok((
            quote!({
                let iterable = #value;
                let start = #start_code;
                let total = #total;
                #result
            }),
            ty,
        ))
    }

    // Emit a fold whose items and totals are objects of one of `classes`. The
    // operator's methods combine the start with the first item, and the total
    // with each later one. An empty source gives the start.
    fn fold_objects(
        &mut self,
        call: &ExprCall,
        fold: &Fold,
        iterable: &Expr,
        start: Option<&Expr>,
        classes: Vec<&'static Class>,
    ) -> Result<Typed> {
        let names: Vec<_> = classes.iter().map(|class| class.name.as_str()).collect();
        let name = names.join(" | ");
        let object = rust_type::of_classes(classes);
        let (mut start_code, mut start_ty) = self.fold_start(fold, start)?;
        if start_ty.receivers().is_some()
            && let Some(converted) = expr::convert((start_code.clone(), start_ty), object)
        {
            (start_code, start_ty) = (converted, object);
        }
        let start_name = start.map_or_else(|| "int".to_owned(), |start| self.python_type(start));
        let (value, source) = self.iterable_source(iterable, &format_ident!("iterable"), false)?;
        let operation = Operation {
            range: call.range(),
            kind: analysis::operators::Operation::Binary(fold.operator),
        };
        if !self.keeps_type(operation, start_ty, object, object)
            || !self.keeps_type(operation, object, object, object)
        {
            let construct = format!(
                "`{}` of `{name}` objects whose operator can return another type",
                fold.name
            );
            return Err(Unsupported::operation(&call.range(), construct));
        }
        let item = |code: TokenStream| -> Result<operators::Operand<'_>> {
            let (code, ty) = expr::unbox(code, object)?;
            Ok(operators::Operand {
                code,
                ty,
                name: name.clone(),
                expr: None,
            })
        };
        let start_operand = operators::Operand {
            code: quote!(start),
            ty: start_ty,
            name: start_name,
            expr: start,
        };
        let (first, _) = self.operate(operation, start_operand, item(quote!(first))?, object)?;
        let total_operand = operators::Operand {
            code: quote!(total),
            ty: object,
            name: name.clone(),
            expr: None,
        };
        let (step, _) = self.operate(operation, total_operand, item(quote!(item))?, object)?;
        let (empty, total, result) = if start_ty == object {
            (quote!(start), quote!(total), object)
        } else {
            (
                expr::boxed((quote!(start), start_ty)),
                expr::boxed((quote!(total), object)),
                RustType::Value,
            )
        };
        Ok((
            quote!({
                let iterable = #value;
                let start = #start_code;
                let mut items = #source.start()?;
                match items.next() {
                    None => #empty,
                    Some(first) => {
                        let first = first?;
                        let mut total = #first;
                        for item in items {
                            let item = item?;
                            total = #step;
                        }
                        #total
                    }
                }
            }),
            result,
        ))
    }

    // The start of a fold, which is that of the function unless the call gives
    // one.
    fn fold_start(&mut self, fold: &Fold, start: Option<&Expr>) -> Result<Typed> {
        if let Some(start) = start {
            return self.expr(start);
        }
        let start = Literal::u8_unsuffixed(fold.start);
        Ok((quote!(PyInt::from(#start)), RustType::Int))
    }

    // The representations of the types of a fold's result, or `None` when
    // one has none.
    fn fold_kinds(&self, call: &ExprCall) -> Option<Vec<RustType>> {
        let elements = match call.inferred_type(&self.model)? {
            Type::Union(union) => union.elements(self.model.db()).to_vec(),
            ty => vec![ty],
        };
        let mut kinds = Vec::new();
        for element in elements {
            let kind = self.rust_type(element).ok()?;
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        Some(kinds)
    }
}

// The value of a fold, converted to the representation of its type.
fn fold_result(total: TokenStream, target: RustType) -> Result<Typed> {
    let number = quote!(#total.number()?);
    Ok(match target {
        RustType::Int => (quote!(#number.integer()?), RustType::Int),
        RustType::F64 => (quote!(#number.float()?), RustType::F64),
        RustType::Complex => (quote!(#number.complex()?), RustType::Complex),
        _ => expr::unbox(total, target)?,
    })
}
