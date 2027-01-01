use super::expr::{discard, supports_comparison};
use super::sequence::Sequence;
use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{CmpOp, Expr, ExprCompare};
use ruff_text_size::Ranged;

use super::expr::{comparator, number};
use super::{Emitter, Unsupported, operands::Operand};
use crate::analysis::dunder::Dunder;
use crate::rust_type::RustType::{self, Dict, List, Tuple};

impl Emitter<'_, '_> {
    pub(super) fn comparison(&mut self, cmp: &ExprCompare) -> Result<TokenStream> {
        if self.compares_unseen(cmp) {
            self.only_inspects(&cmp.operands);
        }
        let first = Operand::Expr(&cmp.operands[0]);
        if cmp.ops.len() == 1 {
            return self.compared(cmp, 0, &first, &Operand::Expr(&cmp.operands[1]));
        }
        // Python evaluates both sides of the first comparison before it
        // compares them.
        let (first, evaluate) = self.held(0, &cmp.operands[0])?;
        let tests = self.chain(cmp, 0, &first)?;
        Ok(evaluate.value(tests))
    }

    // Report whether no code of the program receives an operand, as a method
    // that a comparison calls would.
    fn compares_unseen(&self, cmp: &ExprCompare) -> bool {
        let methods = |op: &CmpOp| -> &[Dunder] {
            match op {
                CmpOp::Is | CmpOp::IsNot => &[],
                CmpOp::Eq => &[Dunder::Eq],
                CmpOp::NotEq => &[Dunder::Ne, Dunder::Eq],
                // Ordering two containers looks for equal items first.
                CmpOp::Lt | CmpOp::Gt => &[Dunder::Lt, Dunder::Gt, Dunder::Eq],
                CmpOp::LtE | CmpOp::GtE => &[Dunder::Le, Dunder::Ge, Dunder::Eq],
                CmpOp::In | CmpOp::NotIn => &[Dunder::Contains, Dunder::Eq],
            }
        };
        !cmp.ops
            .iter()
            .flat_map(methods)
            .any(|&dunder| self.program_defines(dunder))
            || cmp
                .operands
                .iter()
                .all(|operand| self.holds_no_object(operand))
    }

    // Report whether `expr` is a class or a scalar, or a display of those.
    fn holds_no_object(&self, expr: &Expr) -> bool {
        let items = match expr {
            Expr::Tuple(tuple) => &tuple.elts,
            Expr::List(list) => &list.elts,
            Expr::Set(set) => &set.elts,
            _ => {
                return matches!(
                    self.ty(expr),
                    Ok(RustType::Class
                        | RustType::Coroutine
                        | RustType::AsyncGenerator
                        | RustType::Future
                        | RustType::None
                        | RustType::Bool
                        | RustType::Int
                        | RustType::F64
                        | RustType::Complex
                        | RustType::String
                        | RustType::Bytes
                        | RustType::Range)
                );
            }
        };
        items.iter().all(|item| self.holds_no_object(item))
    }

    // Emit the comparisons of a chain from the one at `index`, whose left
    // operand is `left`. Python evaluates each operand once, and stops at the
    // first comparison that is false.
    fn chain(&mut self, cmp: &ExprCompare, index: usize, left: &Operand) -> Result<TokenStream> {
        let right = &cmp.operands[index + 1];
        if index + 1 == cmp.ops.len() {
            return self.compared(cmp, index, left, &Operand::Expr(right));
        }
        let (right, evaluate) = self.held(index + 1, right)?;
        let test = self.compared(cmp, index, left, &right)?;
        // Later operands run only while the comparisons before them are true.
        let bound = self.bound.clone();
        let rest = self.chain(cmp, index + 1, &right)?;
        self.bound = bound;
        Ok(if evaluate.is_empty() {
            quote!((#test && #rest))
        } else {
            evaluate.value(quote!(#test && #rest))
        })
    }

    // Prepare an operand that a chain compares twice or before another
    // operand runs: the code that evaluates it into a temporary, which an
    // operand that code can read again in place does not need.
    fn held<'e>(&mut self, index: usize, expr: &'e Expr) -> Result<(Operand<'e>, Sequence)> {
        let mut sequence = Sequence::default();
        if self.stable(expr) {
            return Ok((Operand::Expr(expr), sequence));
        }
        let (code, ty) = self.expr(expr)?;
        let held = sequence.bind(&format!("o{index}"), code);
        Ok((Operand::Held((held, ty), expr), sequence))
    }

    fn compared(
        &mut self,
        cmp: &ExprCompare,
        index: usize,
        left: &Operand,
        right: &Operand,
    ) -> Result<TokenStream> {
        let op = &cmp.ops[index];
        if matches!(op, CmpOp::Is | CmpOp::IsNot) {
            let test = match self.identity(left, right)? {
                Some(test) => test,
                None => self.is_none(cmp, left, right)?,
            };
            return Ok(negate_if(*op != CmpOp::Is, test));
        }
        if matches!(op, CmpOp::In | CmpOp::NotIn) {
            let test = self.membership(cmp.range(), left, right)?;
            return Ok(negate_if(*op != CmpOp::In, test));
        }
        if !matches!(
            op,
            CmpOp::Eq | CmpOp::NotEq | CmpOp::Lt | CmpOp::LtE | CmpOp::Gt | CmpOp::GtE
        ) {
            bail!(
                "{}: unsupported comparison {}",
                self.location(cmp.start()),
                op.as_str()
            );
        }
        if self.operand_type(left)?.is_set() && self.operand_type(right)?.is_set() {
            return self.set_comparison(*op, left, right);
        }
        let (l, r) = (self.operand_type(left)?, self.operand_type(right)?);
        let set_like = |ty: RustType| ty.is_set() || ty == RustType::DictView;
        if (l == RustType::DictView || r == RustType::DictView) && set_like(l) && set_like(r) {
            return self.dict_view_comparison(*op, left, right);
        }
        let ordering = !matches!(op, CmpOp::Eq | CmpOp::NotEq);
        // Objects of different classes have different Rust types, and an iterator
        // or a function may be an object.
        let union = |ty| {
            matches!(
                ty,
                RustType::Optional(_)
                    | RustType::Object(_)
                    | RustType::Exception
                    | RustType::Function
                    | RustType::Generator
            ) || ty.is_tagged()
        };
        let (l, r) = (self.operand_type(left)?, self.operand_type(right)?);
        if ordering && (l.receivers().is_some() || r.receivers().is_some()) {
            return self.ordered_objects(cmp, index, left, right);
        }
        // A class can equal a function value that calls it.
        let class = l != r && (l == RustType::Class || r == RustType::Class);
        if !ordering
            && (union(l) || union(r) || class)
            && (self.compares(l) || !same_object(l, left, r, right))
        {
            let a = self.tagged_operand(left)?;
            let b = self.tagged_operand(right)?;
            // `!=` asks the object's `__ne__`, which defaults to inverting `==`.
            let test = if *op == CmpOp::NotEq {
                quote!(#a.not_equals(&#b)?)
            } else {
                quote!(#a.equals(&#b)?)
            };
            return Ok(test);
        }
        let (a, l) = self.borrowed_operand(left)?;
        let (b, r) = self.borrowed_operand(right)?;
        if l == r
            && !ordering
            && matches!(l, List | Dict | Tuple | RustType::WeakRef | RustType::Slice)
        {
            let test = quote!(#a.equals(&#b)?);
            return Ok(negate_if(*op != CmpOp::Eq, test));
        }
        if l == r && ordering && matches!(l, List | Tuple | RustType::Slice) {
            self.check_ordered_pair(*op, &cmp.operands[index], &cmp.operands[index + 1])?;
            let order = order(*op);
            return Ok(quote!(#a.compare(&#b, #order)?));
        }
        if !supports_comparison(*op, l, r) {
            return Err(Unsupported::operation(
                cmp,
                format!(
                    "comparing `{}` with `{}` using `{}`",
                    self.python_type(&cmp.operands[index]),
                    self.python_type(&cmp.operands[index + 1]),
                    op.as_str()
                ),
            ));
        }
        let op = comparator(*op);
        if l == r && !(ordering && matches!(l, List | Dict | Tuple | RustType::None)) {
            return Ok(quote!((#a #op #b)));
        }
        // Mixed comparisons convert owned temporaries without moving a local.
        let owned = |operand: &Operand, code: TokenStream, ty| {
            if matches!(operand, Operand::Expr(Expr::Name(_)) | Operand::Held(..))
                && ty == RustType::Int
            {
                quote!(#code.clone())
            } else {
                code
            }
        };
        let a = number((owned(left, a, l), l));
        let b = number((owned(right, b, r), r));
        Ok(quote!((#a #op #b)))
    }

    // Emit the ordering comparison at `index` of `cmp`, where an operand is an
    // object: the methods of its class, which the operands evaluate first.
    fn ordered_objects(
        &mut self,
        cmp: &ExprCompare,
        index: usize,
        left: &Operand,
        right: &Operand,
    ) -> Result<TokenStream> {
        let range = cmp.operands[index]
            .range()
            .cover(cmp.operands[index + 1].range());
        let a = self.value_operand(left)?;
        let b = self.value_operand(right)?;
        let left = self.operator_operand(&cmp.operands[index], a);
        let right = self.operator_operand(&cmp.operands[index + 1], b);
        let (code, _) = self.object_ordering(range, cmp.ops[index], left, right)?;
        // The parentheses keep a block that a chain joins with `&&` an
        // expression.
        Ok(quote!((#code)))
    }

    // Report whether `ty` is a class with an `__eq__` or an `__ne__`.
    fn compares(&self, ty: RustType) -> bool {
        matches!(ty, RustType::Object(class)
            if [Dunder::Eq, Dunder::Ne]
                .into_iter()
                .any(|name| self.classes.method_owner(class.index, name).is_some()))
    }

    fn dict_view_comparison(
        &mut self,
        op: CmpOp,
        left: &Operand,
        right: &Operand,
    ) -> Result<TokenStream> {
        let a = self.tagged_operand(left)?;
        let b = self.tagged_operand(right)?;
        Ok(match op {
            CmpOp::Eq => quote!(#a.equals(&#b)?),
            CmpOp::NotEq => quote!(!#a.equals(&#b)?),
            _ => {
                let order = order(op);
                quote!(#a.compare(&#b, #order)?)
            }
        })
    }

    pub(super) fn is_none(
        &mut self,
        cmp: &ExprCompare,
        left: &Operand,
        right: &Operand,
    ) -> Result<TokenStream> {
        let ((operand, Operand::Expr(Expr::NoneLiteral(_)))
        | (Operand::Expr(Expr::NoneLiteral(_)), operand)) = (left, right)
        else {
            bail!(
                "{}: identity is only supported with None",
                self.location(cmp.start())
            )
        };
        if let Operand::Expr(Expr::Name(name)) = operand
            && let Some((place, storage)) = self.stored(name)
            && (matches!(storage, RustType::Optional(_)) || storage.is_tagged())
        {
            return Ok(quote!(#place.is_none()));
        }
        // An attribute may hold another value than ty expects, so test the
        // value it holds.
        let (code, ty) = match operand {
            Operand::Expr(expr) if expr.is_attribute_expr() => self.observed(expr)?,
            _ => self.borrowed_operand(operand)?,
        };
        Ok(match ty {
            ty if matches!(ty, RustType::Optional(_)) || ty.is_tagged() => {
                quote!(#code.is_none())
            }
            RustType::None => discard(&code, quote!(true)),
            // Reading a local has no effect; a global read can raise.
            _ if matches!(operand, Operand::Held(..))
                || matches!(operand, Operand::Expr(Expr::Name(name))
                    if self.stored(name).is_some()) =>
            {
                quote!(false)
            }
            _ => quote!({ #code; false }),
        })
    }
}

// Report whether both operands, of types `l` and `r`, are objects of one Rust
// type. An attribute may hold another value than ty expects, which `tagged`
// reads as it is, and the emitted types of objects of a class with subclasses
// can differ where ty's do not.
pub(super) fn same_object(l: RustType, left: &Operand, r: RustType, right: &Operand) -> bool {
    let read =
        |operand: &Operand| matches!(operand, Operand::Expr(expr) if expr.is_attribute_expr());
    l == r && matches!(l, RustType::Object(class) if !class.extended) && !read(left) && !read(right)
}

// The runtime's name for the ordering operator `op`.
pub(super) fn order(op: CmpOp) -> TokenStream {
    match op {
        CmpOp::Lt => quote!(rt::Order::Lt),
        CmpOp::LtE => quote!(rt::Order::Le),
        CmpOp::Gt => quote!(rt::Order::Gt),
        CmpOp::GtE => quote!(rt::Order::Ge),
        _ => unreachable!("an ordering operator"),
    }
}

// Negate `test` when `negated`.
fn negate_if(negated: bool, test: TokenStream) -> TokenStream {
    if negated { quote!((!#test)) } else { test }
}
