use anyhow::Result;
use proc_macro2::TokenStream;
use quote::{format_ident, quote};
use ruff_python_ast::{CmpOp, ExprCompare};

use super::function::Emitter;
use super::numbers::binds_in;
use super::sites::{self, Check};
use super::values::{self, Repr, Shape, Value};

impl Emitter<'_, '_> {
    // A comparison as a condition, where its parts allow a Rust `bool`.
    pub(super) fn compare_condition(
        &mut self,
        compare: &ExprCompare,
    ) -> Result<Option<TokenStream>> {
        if compare.ops.len() != 1 {
            return Ok(None);
        }
        let [left, right] = compare.operands.as_ref() else {
            return Ok(None);
        };
        let shapes = (self.shape(left)?, self.shape(right)?);
        let object = !Self::native_pair(shapes, compare.ops[0]);
        let left_value = self.expr(left)?;
        let a = self.fresh("c");
        let pended = self.pend(&left_value, &a, object);
        let right_value = self.expr(right)?;
        let shared = self.unpend(pended);
        let left_value = left_value.rebinding(|local| binds_in(right, local));
        // Bind both operands in source order first, since the test of
        // `a in b` names `b` before `a`.
        let b = self.fresh("c");
        let (left_code, left) = left_value.into_temporary(&a, object, shared);
        let (right_code, right) = right_value.into_temporary(&b, object, false);
        // From 3.13 the comparison tests its result's truth itself.
        let site = self.site(compare.range, sites::COMPARE);
        let truth =
            Self::pair(left, right, shapes, compare.ops[0], true, compare, site)?.truth(site);
        Ok(Some(quote!({ #left_code #right_code #truth })))
    }

    pub(super) fn compare(&mut self, compare: &ExprCompare) -> Result<Value> {
        let shapes = compare
            .operands
            .iter()
            .map(|expr| self.shape(expr))
            .collect::<Result<Vec<_>>>()?;
        // An operand that either of its comparisons takes as an object is
        // shared before it is bound.
        let objects: Vec<_> = (0..compare.operands.len())
            .map(|index| {
                let pair =
                    |at: usize| !Self::native_pair((shapes[at], shapes[at + 1]), compare.ops[at]);
                (index > 0 && pair(index - 1)) || (index < compare.ops.len() && pair(index))
            })
            .collect();
        // Later operands run before the comparisons that take an operand.
        let mut operands = Vec::new();
        let mut pended = Vec::new();
        let mut names = Vec::new();
        for (index, operand) in compare.operands.iter().enumerate() {
            let later = &compare.operands[index + 1..];
            let value = self
                .expr(operand)?
                .rebinding(|local| later.iter().any(|expr| binds_in(expr, local)));
            let name = self.fresh("c");
            pended.push(self.pend(&value, &name, objects[index]));
            operands.push(value);
            names.push(name);
        }
        let mut shared: Vec<_> = pended
            .into_iter()
            .rev()
            .map(|pended| self.unpend(pended))
            .collect();
        shared.reverse();
        let (operand_codes, operands): (Vec<_>, Vec<_>) = operands
            .into_iter()
            .zip(&names)
            .zip(objects)
            .zip(shared)
            .map(|(((value, name), object), shared)| value.into_temporary(name, object, shared))
            .unzip();
        let mut results = Vec::new();
        for (index, op) in compare.ops.iter().enumerate() {
            let (a, b) = (&names[index], &names[index + 1]);
            let left = operands[index].bound_to(quote!(#a.clone()));
            let right = operands[index + 1].bound_to(quote!(#b.clone()));
            let shapes = (shapes[index], shapes[index + 1]);
            // `is` and `is not` run as `IS_OP`, which cannot fail.
            let nth = compare.ops[..index]
                .iter()
                .filter(|op| !matches!(op, CmpOp::Is | CmpOp::IsNot))
                .count();
            let site = self.site_nth(compare.range, sites::COMPARE, nth);
            results.push(Self::pair(left, right, shapes, *op, false, compare, site)?);
        }
        // Each comparison but the last tests its result's truth, at the
        // chain's positions.
        let tests: Vec<_> = (0..compare.ops.len() - 1)
            .map(|nth| self.truth_site(compare.range, nth))
            .collect();
        // A chain evaluates each operand once, and stops at the first false
        // comparison, whose result it returns.
        let all_bool = results.iter().all(|result| result.repr == Repr::Bool);
        let repr = if all_bool { Repr::Bool } else { Repr::Obj };
        let mut results = results.into_iter().rev();
        let last = results.next().expect("a comparison compares");
        let mut code = last.into_repr(repr);
        let count = results.len();
        for (index, result) in results.enumerate() {
            let position = count - index;
            let next_code = &operand_codes[position + 1];
            let result = result.into_repr(repr);
            code = if all_bool {
                quote!({ let r = #result; if !r { r } else { #next_code #code } })
            } else {
                let truth = tests[position - 1].on(&quote!(r.is_truthy()));
                quote!({ let r = #result; if !#truth { r } else { #next_code #code } })
            };
        }
        let (first_code, second_code) = (&operand_codes[0], &operand_codes[1]);
        Ok(Value::new(quote!({ #first_code #second_code #code }), repr))
    }

    /// Whether [`Emitter::pair`] compares operands of `shapes` with `op` as
    /// numbers, which never takes an operand as an object unless its
    /// holding is.
    pub(super) fn native_pair(shapes: (Shape, Shape), op: CmpOp) -> bool {
        !matches!(op, CmpOp::In | CmpOp::NotIn | CmpOp::Is | CmpOp::IsNot)
            && matches!(
                shapes,
                (Shape::Int, Shape::Int) | (Shape::Float, Shape::Float)
            )
    }

    // One comparison of evaluated operands. As a condition, a comparison
    // without a native arm takes its result's truth; as a value it keeps
    // the result.
    pub(super) fn pair(
        left: Value,
        right: Value,
        shapes: (Shape, Shape),
        op: CmpOp,
        condition: bool,
        compare: &ExprCompare,
        site: Check,
    ) -> Result<Value> {
        let method = match op {
            CmpOp::Lt => "lt",
            CmpOp::LtE => "le",
            CmpOp::Gt => "gt",
            CmpOp::GtE => "ge",
            CmpOp::Eq => "eq",
            CmpOp::NotEq => "ne",
            CmpOp::In | CmpOp::NotIn => {
                let (a, b) = (left.into_object(), right.into_object());
                let not = (op == CmpOp::NotIn).then(|| quote!(!));
                let contains = site.on(&quote!((#b).contains(&#a)));
                return Ok(Value::new(quote!(#not #contains), Repr::Bool));
            }
            CmpOp::Is | CmpOp::IsNot => {
                // A native number has no identity of its own.
                if [&left, &right]
                    .iter()
                    .any(|value| matches!(value.repr, Repr::Int | Repr::Float))
                {
                    return Err(Self::block(compare.range, "an identity test of a number"));
                }
                let (a, b) = (left.into_object(), right.into_object());
                let not = (op == CmpOp::IsNot).then(|| quote!(!));
                return Ok(Value::new(quote!(#not (#a).is(&#b)), Repr::Bool));
            }
        };
        let method = format_ident!("{method}");
        let fast = match shapes {
            (Shape::Int, Shape::Int) => Some(Repr::Int),
            (Shape::Float, Shape::Float) => Some(Repr::Float),
            _ => None,
        };
        if let Some(repr) = fast {
            let fast = format_ident!("fast_{method}");
            if condition {
                let code = values::native_op(
                    left,
                    right,
                    (repr, repr),
                    |a, b| quote!((#a).#fast(&#b)),
                    |a, b| site.on(&quote!((#a).#method(py, &#b))),
                );
                return Ok(Value::new(code, Repr::Bool));
            }
            // A subclass's rich comparison may return any object.
            let method = format_ident!("{method}_value");
            let code = values::native_op(
                left,
                right,
                (repr, repr),
                |a, b| quote!((#a).#fast(&#b).map(|value| PyBool::new(py, value).to_owned().into_any())),
                |a, b| site.on(&quote!((#a).#method(py, &#b))),
            );
            return Ok(Value::object(code));
        }
        let (a, b) = (left.into_object(), right.into_object());
        if condition {
            return Ok(Value::new(site.on(&quote!((#a).#method(&#b))), Repr::Bool));
        }
        let op = format_ident!(
            "{}",
            match op {
                CmpOp::Lt => "Lt",
                CmpOp::LtE => "Le",
                CmpOp::Gt => "Gt",
                CmpOp::GtE => "Ge",
                CmpOp::Eq => "Eq",
                _ => "Ne",
            }
        );
        Ok(Value::object(site.on(&quote!(
            (#a).rich_compare(&#b, pyo3::basic::CompareOp::#op)
        ))))
    }
}
