//! Binary operators on values of built-in types, for which generated code calls
//! the runtime directly.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_text_size::Ranged;

use super::{
    super::{
        Emitter,
        expr::{self, Typed, convert, number},
        sequence::Sequence,
        sets,
    },
    Operand, Operation,
};
use crate::{
    analysis::{
        operators::{Builtin, Side},
        ownership::Operations,
    },
    hir::{ops::HirOperator, resolve::builtins},
    rust_type::RustType::{self, Bool, Complex, Dict, F64, List},
};

impl Emitter<'_, '_> {
    // Emit `builtin` on two evaluated operands, each of which the code uses once.
    // An object among them counts repetitions, or gives a list or a dict its
    // items.
    pub(super) fn builtin_operation(
        &mut self,
        operation: Operation,
        builtin: Builtin,
        left: Operand,
        right: Operand,
    ) -> Result<Typed> {
        let (l, r) = (left.ty, right.ty);
        let (a, b) = (left.code, right.code);
        Ok(match builtin {
            Builtin::Arithmetic(op) => {
                let exponent = right.expr.and_then(builtins::signed_literal);
                arithmetic((a, l), op, (b, r), exponent)
            }
            Builtin::Bitwise(op) => bitwise((a, l), op, (b, r)),
            Builtin::Concatenate => {
                let code = match l {
                    RustType::String => quote!((#a + &#b)),
                    RustType::Bytes => quote!(#a.concat(&#b)?),
                    _ => quote!(#a.concat(&#b)),
                };
                (code, l)
            }
            Builtin::Repeat(Side::Right) => {
                let count = self.count(operation, (b, r))?;
                (repeat((&a, l), &count), l)
            }
            // The count on the left is evaluated before the sequence.
            Builtin::Repeat(Side::Left) => {
                let count = self.count(operation, (a, l))?;
                let mut sequence = Sequence::default();
                sequence.bind("count", Operations::owned(count));
                (sequence.block(repeat((&b, r), &quote!(count))), r)
            }
            Builtin::CombineSets(op) => (sets::binary(&a, op, &b), l),
            Builtin::CombineDictView(op, Side::Left) => {
                let range = right.expr.map_or(operation.range, Ranged::range);
                let source = self.source_of((b, r), range, Some(right.name))?;
                let method = match op {
                    HirOperator::BitOr => format_ident!("union"),
                    HirOperator::BitAnd => format_ident!("intersection"),
                    HirOperator::Sub => format_ident!("difference"),
                    HirOperator::BitXor => format_ident!("symmetric_difference"),
                    _ => unreachable!("only set operators combine dict views"),
                };
                (quote!(#a.#method(#source)?), RustType::Set)
            }
            Builtin::CombineDictView(op, Side::Right) => {
                let range = left.expr.map_or(operation.range, Ranged::range);
                let mut sequence = Sequence::default();
                let other = sequence.bind("other", a);
                let view = sequence.bind("view", b);
                let source = self.source_of((other, l), range, Some(left.name))?;
                let method = match op {
                    HirOperator::BitOr => format_ident!("union"),
                    HirOperator::BitAnd => format_ident!("intersection"),
                    HirOperator::Sub => format_ident!("rdifference"),
                    HirOperator::BitXor => format_ident!("symmetric_difference"),
                    _ => unreachable!("only set operators combine dict views"),
                };
                (
                    sequence.block(quote!(#view.#method(#source)?)),
                    RustType::Set,
                )
            }
            Builtin::MergeDicts => {
                let code = quote!({
                    let (left, right) = (&#a, &#b);
                    let merged = left.copy()?;
                    merged.update(right)?;
                    merged
                });
                (code, Dict)
            }
            Builtin::UpdateSet(op) => (sets::augmented(&a, op, &b), l),
            Builtin::UpdateDict => {
                let range = right.expr.map_or(operation.range, Ranged::range);
                self.dict_augmented_union(range, right.name, a, (b, r))?
            }
            Builtin::ExtendList => {
                let range = right.expr.map_or(operation.range, Ranged::range);
                let source = self.source_of((b, r), range, Some(right.name))?;
                (updated_list(a, &quote!(list.extend(#source)?;)), List)
            }
            Builtin::RepeatList => {
                let count = self.count(operation, (b, r))?;
                let update = quote!(list.repeat_in_place(&#count)?;);
                (updated_list(a, &update), List)
            }
        })
    }

    // The count of a repetition, which an object gives with `__index__`.
    fn count(&mut self, operation: Operation, (code, ty): Typed) -> Result<TokenStream> {
        if ty.receivers().is_some() {
            return self.object_index(operation.range, (code, ty));
        }
        Ok(convert((code, ty), RustType::Int).expect("a count converts to int"))
    }
}

// Update `list`, which every alias sees, and give it as the value.
fn updated_list(list: TokenStream, update: &TokenStream) -> TokenStream {
    let list = Operations::owned(list);
    quote!({
        let list = #list;
        #update
        list
    })
}

fn repeat((sequence, ty): (&TokenStream, RustType), count: &TokenStream) -> TokenStream {
    if ty == RustType::String {
        quote!(rt::strings::repeat(&#sequence, &#count)?)
    } else {
        quote!(#sequence.repeat(&#count)?)
    }
}

// Emit an arithmetic operation on two numbers. `exponent` is the right operand
// when it is an integer literal.
fn arithmetic((a, l): Typed, op: HirOperator, (b, r): Typed, exponent: Option<i64>) -> Typed {
    use HirOperator::{Add, Div, FloorDiv, Mod, Mult, Pow, Sub};
    match (op, l, r) {
        (Mult, Complex, Complex) => {
            return (quote!(rt::complex::multiply(#a, #b, PYTHON)), Complex);
        }
        (Add | Sub | Mult, RustType::Int, RustType::Int) => {
            let op = operator(op);
            return (quote!((#a #op #b)), l);
        }
        (Add | Sub | Mult, F64, F64) | (Add | Sub, Complex, Complex) => {
            let op = operator(op);
            return (expr::fresh(&quote!(#a #op #b)), l);
        }
        (Div, RustType::Int, RustType::Int) => return (quote!(#a.true_div(#b)?), F64),
        (FloorDiv, RustType::Int, RustType::Int) => return (quote!(#a.divmod(#b)?.0), l),
        (Mod, RustType::Int, RustType::Int) => return (quote!(#a.modulo(#b)?), l),
        _ => {}
    }
    let operation = match op {
        Add => quote!(Add),
        Sub => quote!(Sub),
        Mult => quote!(Mul),
        Div => quote!(Div),
        FloorDiv => quote!(FloorDiv),
        Mod => quote!(Mod),
        Pow => quote!(Pow),
        _ => unreachable!("no other operator is arithmetic"),
    };
    let integers = matches!((l, r), (Bool | RustType::Int, Bool | RustType::Int));
    let (a, b) = (number((a, l)), number((b, r)));
    let result = quote!(#a.binary(Op::#operation, #b, PYTHON)?);
    // An integer raised to a power that is not negative is an integer.
    if op == Pow && integers && exponent.is_some_and(|exponent| exponent >= 0) {
        return (quote!(#result.integer()?), RustType::Int);
    }
    (result, RustType::Number)
}

// Emit a bitwise operation or a shift between two integers. Two booleans
// give a boolean, except from a shift, so an operand that may be one keeps the
// result tagged.
fn bitwise((a, l): Typed, op: HirOperator, (b, r): Typed) -> Typed {
    let int = |value| convert(value, RustType::Int).expect("an operand converts to int");
    match op {
        HirOperator::LShift => {
            let (a, b) = (int((a, l)), int((b, r)));
            return (quote!(#a.shift_left(&#b, PYTHON)?), RustType::Int);
        }
        HirOperator::RShift => {
            let (a, b) = (int((a, l)), int((b, r)));
            return (quote!(#a.shift_right(&#b)?), RustType::Int);
        }
        _ => {}
    }
    let op = operator(op);
    if l == Bool && r == Bool {
        return (quote!((#a #op #b)), Bool);
    }
    if l != RustType::Int && r != RustType::Int {
        let (a, b) = (number((a, l)), number((b, r)));
        return (quote!((#a #op #b)?), RustType::Number);
    }
    let (a, b) = (int((a, l)), int((b, r)));
    (quote!((#a #op #b)), RustType::Int)
}

fn operator(op: HirOperator) -> TokenStream {
    match op {
        HirOperator::Add => quote!(+),
        HirOperator::Sub => quote!(-),
        HirOperator::Mult => quote!(*),
        HirOperator::BitAnd => quote!(&),
        HirOperator::BitOr => quote!(|),
        HirOperator::BitXor => quote!(^),
        _ => unreachable!("no other Python operator maps to a Rust one"),
    }
}
