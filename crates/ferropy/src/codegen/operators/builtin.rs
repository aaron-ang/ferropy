//! Binary operators between values of built-in types.

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{Expr, Operator};
use ruff_text_size::Ranged;

use super::super::{
    Emitter, Unsupported,
    expr::{Typed, convert, number, signed_literal},
    sequence::Sequence,
    sets,
};
use crate::{
    analysis::ownership::Operations,
    rust_type::RustType::{self, Bool, Complex, Dict, F64, List, Tuple},
    syntax,
};

// Report whether the emitter translates `left op right` for these operand
// types. Strings and bytes only concatenate, and other operations need numbers.
fn supports_binary(left: RustType, op: Operator, right: RustType) -> bool {
    if left == right && matches!(left, RustType::String | RustType::Bytes | List | Tuple) {
        return op == Operator::Add;
    }
    syntax::arithmetic(op) && left.is_numeric() && right.is_numeric()
}

// Emit a bitwise operation or a shift between two integers. Two booleans
// give a boolean, except from a shift, so an operand that may be one keeps the
// result tagged.
fn bitwise(
    (a, l): (&TokenStream, RustType),
    op: Operator,
    (b, r): (&TokenStream, RustType),
) -> Option<Typed> {
    use Operator::{BitAnd, BitOr, BitXor, LShift, RShift};
    let logical = matches!(op, BitAnd | BitOr | BitXor);
    if !logical && !matches!(op, LShift | RShift) {
        return None;
    }
    if logical && l == Bool && r == Bool {
        let op = operator(op);
        return Some((quote!((#a #op #b)), Bool));
    }
    if logical && l != RustType::Int && r != RustType::Int {
        let (a, b) = (number((a.clone(), l)), number((b.clone(), r)));
        let op = operator(op);
        return Some((quote!((#a #op #b)?), RustType::Number));
    }
    let a = convert((a.clone(), l), RustType::Int)?;
    let b = convert((b.clone(), r), RustType::Int)?;
    let code = match op {
        LShift => quote!(#a.shift_left(&#b, PYTHON)?),
        RShift => quote!(#a.shift_right(&#b)?),
        _ => {
            let op = operator(op);
            quote!((#a #op #b))
        }
    };
    Some((code, RustType::Int))
}

pub(in crate::codegen) fn is_count(ty: RustType) -> bool {
    matches!(ty, Bool | RustType::Int | RustType::Number)
}

// Repeat a sequence. Python evaluates the left operand first, so a count on
// the left is evaluated before the sequence.
pub(in crate::codegen) fn repeat(sequence: Typed, count: Typed, count_first: bool) -> TokenStream {
    let string = sequence.1 == RustType::String;
    let sequence = sequence.0;
    let count = convert(count, RustType::Int).expect("a count converts to int");
    let call = |count: TokenStream| {
        if string {
            quote!(rt::strings::repeat(&#sequence, &#count)?)
        } else {
            quote!(#sequence.repeat(&#count)?)
        }
    };
    if count_first {
        let call = call(quote!(count));
        let mut sequence = Sequence::default();
        sequence.bind("count", Operations::owned(count));
        sequence.block(call)
    } else {
        call(count)
    }
}

fn operator(op: Operator) -> TokenStream {
    match op {
        Operator::Add => quote!(+),
        Operator::Sub => quote!(-),
        Operator::Mult => quote!(*),
        Operator::BitAnd => quote!(&),
        Operator::BitOr => quote!(|),
        Operator::BitXor => quote!(^),
        _ => unreachable!("no other Python operator maps to a Rust one"),
    }
}

impl Emitter<'_, '_> {
    pub(in crate::codegen) fn binary(
        &self,
        operands: [&Expr; 2],
        (a, l): Typed,
        op: Operator,
        (b, r): Typed,
    ) -> Result<Typed> {
        use Operator::{Add, Div, FloorDiv, Mod, Mult, Pow, Sub};
        if (l, r, op) == (Dict, Dict, Operator::BitOr) {
            let code = quote!({
                let (left, right) = (&#a, &#b);
                let merged = left.copy()?;
                merged.update(right)?;
                merged
            });
            return Ok((code, Dict));
        }
        if (l, r, op) == (RustType::String, RustType::String, Add) {
            return Ok((quote!((#a + &#b)), RustType::String));
        }
        if (l, r, op) == (RustType::Bytes, RustType::Bytes, Add) {
            return Ok((quote!(#a.concat(&#b)?), RustType::Bytes));
        }
        if (l, r, op) == (List, List, Add) {
            return Ok((quote!(#a.concat(&#b)), List));
        }
        if (l, r, op) == (Tuple, Tuple, Add) {
            return Ok((quote!(#a.concat(&#b)), Tuple));
        }
        if l.is_set()
            && r.is_set()
            && let Some(code) = sets::binary(&a, op, &b)
        {
            return Ok((code, l));
        }
        if op == Mult && l.is_sequence() && is_count(r) {
            return Ok((repeat((a, l), (b, r), false), l));
        }
        if op == Mult && is_count(l) && r.is_sequence() {
            return Ok((repeat((b, r), (a, l), true), r));
        }
        if is_count(l)
            && is_count(r)
            && let Some(result) = bitwise((&a, l), op, (&b, r))
        {
            return Ok(result);
        }
        if !supports_binary(l, op, r) {
            let range = operands[0].range().cover(operands[1].range());
            return Err(Unsupported::operation(
                &range,
                format!(
                    "`{}` between `{}` and `{}`",
                    op.as_str(),
                    self.python_type(operands[0]),
                    self.python_type(operands[1])
                ),
            ));
        }
        if (l, r, op) == (Complex, Complex, Mult) {
            return Ok((quote!(rt::complex::multiply(#a, #b, PYTHON)), Complex));
        }
        if l == r && matches!(l, RustType::Int | F64 | Complex) && matches!(op, Add | Sub | Mult) {
            let op = operator(op);
            let code = quote!(#a #op #b);
            return Ok(if l == RustType::Int {
                (quote!((#code)), l)
            } else {
                (Self::fresh(&code), l)
            });
        }
        if l == RustType::Int && r == l && op != Pow {
            return Ok(match op {
                Div => (quote!(#a.true_div(#b)?), F64),
                FloorDiv => (quote!(#a.divmod(#b)?.0), l),
                Mod => (quote!(#a.modulo(#b)?), l),
                _ => unreachable!(),
            });
        }
        let operation = match op {
            Add => quote!(Add),
            Sub => quote!(Sub),
            Mult => quote!(Mul),
            Div => quote!(Div),
            FloorDiv => quote!(FloorDiv),
            Mod => quote!(Mod),
            Pow => quote!(Pow),
            _ => unreachable!(),
        };
        let (a, b) = (number((a, l)), number((b, r)));
        let result = quote!(#a.binary(Op::#operation, #b, PYTHON)?);
        // An integer raised to a power that is not negative is an integer.
        if op == Pow
            && matches!(l, Bool | RustType::Int)
            && matches!(r, Bool | RustType::Int)
            && signed_literal(operands[1]).is_some_and(|exponent| exponent >= 0)
        {
            return Ok((quote!(#result.integer()?), RustType::Int));
        }
        Ok((result, RustType::Number))
    }
}
