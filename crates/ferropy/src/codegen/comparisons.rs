use super::expr::{discard, supports_comparison};
use anyhow::{Result, bail};
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{CmpOp, Expr, ExprCompare};
use ruff_text_size::Ranged;

use super::expr::{comparator, number};
use super::{Emitter, Unsupported};
use crate::rust_type::RustType::{self, Dict, List, Tuple};

impl Emitter<'_, '_> {
    pub(super) fn comparison(&mut self, cmp: &ExprCompare) -> Result<TokenStream> {
        let ([op], [left, right]) = (cmp.ops.as_ref(), cmp.operands.as_ref()) else {
            bail!(
                "{}: chained comparisons are unsupported",
                self.location(cmp.start())
            )
        };
        if matches!(op, CmpOp::Is | CmpOp::IsNot) {
            let test = self.is_none(cmp, left, right)?;
            return Ok(if *op == CmpOp::Is {
                test
            } else {
                quote!((!#test))
            });
        }
        if matches!(op, CmpOp::In | CmpOp::NotIn) {
            let test = self.membership(cmp, left, right)?;
            return Ok(if *op == CmpOp::In {
                test
            } else {
                quote!((!#test))
            });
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
        if self.ty(left)?.is_set() && self.ty(right)?.is_set() {
            return self.set_comparison(*op, left, right);
        }
        let ordering = !matches!(op, CmpOp::Eq | CmpOp::NotEq);
        let union = |ty| matches!(ty, RustType::Optional(_) | RustType::Value);
        if !ordering && (union(self.ty(left)?) || union(self.ty(right)?)) {
            let a = self.tagged(left)?;
            let b = self.tagged(right)?;
            let test = quote!(#a.equals(&#b)?);
            return Ok(if *op == CmpOp::Eq {
                test
            } else {
                quote!((!#test))
            });
        }
        let (a, l) = self.borrowed(left)?;
        let (b, r) = self.borrowed(right)?;
        if l == r && !ordering && matches!(l, List | Dict | Tuple) {
            let test = quote!(#a.equals(&#b)?);
            return Ok(if *op == CmpOp::Eq {
                test
            } else {
                quote!((!#test))
            });
        }
        if l == r && ordering && matches!(l, List | Tuple) {
            let order = match op {
                CmpOp::Lt => quote!(Lt),
                CmpOp::LtE => quote!(Le),
                CmpOp::Gt => quote!(Gt),
                CmpOp::GtE => quote!(Ge),
                _ => unreachable!("an ordering operator"),
            };
            return Ok(quote!(#a.compare(&#b, rt::Order::#order)?));
        }
        if !supports_comparison(*op, l, r) {
            return Err(Unsupported::error(
                cmp,
                "unsupported-operation",
                format!(
                    "comparing `{}` with `{}` using `{}`",
                    self.python_type(left),
                    self.python_type(right),
                    op.as_str()
                ),
                false,
            ));
        }
        let op = comparator(*op);
        if l == r && !(ordering && matches!(l, List | Dict | Tuple | RustType::None)) {
            return Ok(quote!((#a #op #b)));
        }
        // Mixed comparisons convert owned temporaries without moving a local.
        let owned = |expr: &Expr, code: TokenStream, ty| {
            if matches!(expr, Expr::Name(_)) && ty == RustType::Int {
                quote!(#code.clone())
            } else {
                code
            }
        };
        let a = number((owned(left, a, l), l));
        let b = number((owned(right, b, r), r));
        Ok(quote!((#a #op #b)))
    }

    // Identity between objects other than `None` waits for classes.
    pub(super) fn is_none(
        &mut self,
        cmp: &ExprCompare,
        left: &Expr,
        right: &Expr,
    ) -> Result<TokenStream> {
        let ((operand, Expr::NoneLiteral(_)) | (Expr::NoneLiteral(_), operand)) = (left, right)
        else {
            bail!(
                "{}: identity is only supported with None",
                self.location(cmp.start())
            )
        };
        if let Expr::Name(name) = operand
            && let Some((place, RustType::Optional(_) | RustType::Value)) = self.stored(name)
        {
            return Ok(quote!(#place.is_none()));
        }
        let (code, ty) = self.borrowed(operand)?;
        Ok(match ty {
            RustType::Optional(_) | RustType::Value => quote!(#code.is_none()),
            RustType::None => discard(&code, quote!(true)),
            // Reading a local has no effect; a global read can raise.
            _ if matches!(operand, Expr::Name(name) if self.stored(name).is_some()) => {
                quote!(false)
            }
            _ => quote!({ #code; false }),
        })
    }

    // Python evaluates the needle before the container.
    pub(super) fn membership(
        &mut self,
        cmp: &ExprCompare,
        left: &Expr,
        right: &Expr,
    ) -> Result<TokenStream> {
        let haystack = self.ty(right)?;
        if haystack == RustType::String {
            let needle = self.string(left)?;
            let haystack = self.string(right)?;
            return Ok(quote!(rt::strings::contains(&#needle, &#haystack)));
        }
        if !matches!(haystack, List | Dict | Tuple) && !haystack.is_set() {
            bail!(
                "{}: unsupported membership test",
                self.location(cmp.start())
            );
        }
        let needle = self.boxed(left)?;
        let python = haystack.is_set().then(|| quote!(, PYTHON));
        // Reading a local in place has no side effects, so it can follow the
        // needle directly. Unwrapping or unboxing it can fail, so it cannot.
        if let Expr::Name(name) = right {
            let (haystack, _) = self.read(name, false)?;
            if self
                .stored(name)
                .is_some_and(|(place, _)| self.ownership.same_place(&place, &haystack))
            {
                return Ok(quote!(#haystack.contains(&#needle #python)?));
            }
        }
        let (haystack, _) = self.expr(right)?;
        Ok(quote!(({ let needle = #needle; #haystack.contains(&needle #python)? })))
    }
}
