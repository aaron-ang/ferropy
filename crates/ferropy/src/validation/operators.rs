//! Check the operators that call methods of an object of a class the program
//! defines: binary and augmented operators for every pair of classes that the
//! operands can be, and unary operators and `abs` for every class.

use ruff_python_ast::{
    CmpOp, Expr, ExprBinOp, ExprCall, ExprCompare, ExprUnaryOp, Operator, StmtAugAssign,
};
use ruff_text_size::{Ranged, TextRange};

use super::Validator;
use crate::{
    analysis::{
        aliases::InferredType,
        dunder::Dunder,
        operators::{self, Attempt, Operation, Side},
    },
    rust_type::RustType,
    syntax::Unsupported,
};

impl Validator<'_, '_> {
    // The construct for an `@` whose operands are both values that are not
    // objects of the program, which the emitter does not translate.
    pub(super) fn unsupported_matmul(&self, expr: &Expr) -> Option<Unsupported> {
        let Expr::BinOp(binary) = expr else {
            return None;
        };
        let object =
            |operand: &Expr| matches!(self.operand_type(operand), Some(RustType::Object(_)));
        (binary.op == Operator::MatMult && !object(&binary.left) && !object(&binary.right))
            .then(|| Unsupported::new("`@` operator", false))
    }

    // Check the methods that `binary` calls for each pair of classes its
    // operands can be.
    pub(super) fn check_operator(&mut self, binary: &ExprBinOp) {
        let Some(result) = binary
            .inferred_type(self.model)
            .and_then(|ty| self.rust_type(ty).ok())
        else {
            return;
        };
        let operands = (binary.left.as_ref(), binary.right.as_ref());
        let operation = Operation::Binary(binary.op);
        self.check_pairs(binary.range(), operation, operands, result);
    }

    // Check the methods that each ordering comparison of `compare` calls, whose
    // result is a `bool`.
    pub(super) fn check_comparison(&mut self, compare: &ExprCompare) {
        for (index, &op) in compare.ops.iter().enumerate() {
            if !matches!(op, CmpOp::Lt | CmpOp::LtE | CmpOp::Gt | CmpOp::GtE) {
                continue;
            }
            let operands = (&compare.operands[index], &compare.operands[index + 1]);
            let range = operands.0.range().cover(operands.1.range());
            self.check_pairs(range, Operation::Ordering(op), operands, RustType::Bool);
        }
    }

    // Check the methods that an augmented assignment calls, whose result is
    // stored in its target.
    pub(super) fn check_augmented(&mut self, assign: &StmtAugAssign) {
        let Some(target) = self.operand_type(&assign.target) else {
            return;
        };
        // A list extends itself with any iterable, as the emitter has always
        // done, so no method of an object is called.
        if assign.op == Operator::Add && target == RustType::List {
            return;
        }
        let operands = (assign.target.as_ref(), assign.value.as_ref());
        let operation = Operation::Augmented(assign.op);
        self.check_pairs(assign.range(), operation, operands, target);
    }

    // Check the method that a unary operator calls for each class of its
    // operand, against the type of the expression.
    pub(super) fn check_unary(&mut self, expr: &Expr, unary: &ExprUnaryOp) {
        let Some(dunder) = operators::unary_method(unary.op) else {
            return;
        };
        let subject = format!("a `{unary}`", unary = unary.op);
        self.check_method(expr, &unary.operand, dunder, &subject);
    }

    // Check the method that `abs` calls on its argument.
    pub(super) fn check_abs(&mut self, expr: &Expr, call: &ExprCall) {
        if let [argument] = call.arguments.args.as_ref() {
            self.check_method(expr, argument, Dunder::Abs, "the `abs()` call");
        }
    }

    // Check the method that a unary operator or `abs` calls on an object of
    // each class that `operand` can be. The method takes no other operand, so
    // only its result can fail to fit the expression.
    fn check_method(&mut self, expr: &Expr, operand: &Expr, dunder: Dunder, subject: &str) {
        let Some(ty @ RustType::Object(_)) = self.operand_type(operand) else {
            return;
        };
        let Some(result) = expr
            .inferred_type(self.model)
            .and_then(|ty| self.rust_type(ty).ok())
        else {
            return;
        };
        for concrete in self.concrete(ty).into_iter().flatten() {
            let Some(attempt) =
                operators::unary_attempt(self.program, self.classes, dunder, concrete)
            else {
                continue;
            };
            let pair = Pair {
                subject: subject.to_owned(),
                types: (ty, ty),
                result,
            };
            if let Some(construct) = self.attempt_error(&pair, &attempt) {
                self.unsupported(expr.range(), &Unsupported::new(construct, false));
                return;
            }
        }
    }

    // Report the first attempt, for each pair of classes that the operands can
    // be, that the emitter could not pass an operand to or use the result of.
    fn check_pairs(
        &mut self,
        range: TextRange,
        operation: Operation,
        (left_expr, right_expr): (&Expr, &Expr),
        result: RustType,
    ) {
        let (Some(left), Some(right)) =
            (self.operand_type(left_expr), self.operand_type(right_expr))
        else {
            return;
        };
        let formats =
            matches!(operation, Operation::Binary(op) if operators::formats_text(op, left));
        if !matches!(left, RustType::Object(_)) && !matches!(right, RustType::Object(_)) || formats
        {
            return;
        }
        let classes = self.classes;
        let subject = match operation {
            Operation::Binary(op) => format!("a `{}`", op.as_str()),
            Operation::Augmented(op) => format!("a `{}=`", op.as_str()),
            Operation::Ordering(op) => format!("a `{}`", op.as_str()),
        };
        for a in self.concrete(left) {
            for b in self.concrete(right) {
                let attempts = operation.attempts(self.program, classes, a, b);
                let pair = Pair {
                    subject: subject.clone(),
                    types: (left, right),
                    result,
                };
                for attempt in &attempts {
                    if let Some(construct) = self.attempt_error(&pair, attempt) {
                        self.unsupported(range, &Unsupported::new(construct, false));
                        return;
                    }
                }
            }
        }
    }

    // The type of an operand, or `None` when ty gives it no Rust type.
    fn operand_type(&self, operand: &Expr) -> Option<RustType> {
        operand
            .inferred_type(self.model)
            .and_then(|ty| self.rust_type(ty).ok())
    }

    // The classes that an operand of type `ty` can be: each class of the
    // program in its family, or `None` for a value of another type.
    fn concrete(&self, ty: RustType) -> Vec<Option<usize>> {
        match ty {
            RustType::Object(class) => self.program.classes.family(class.index).map(Some).collect(),
            _ => vec![None],
        }
    }

    // The construct that keeps the emitter from calling one attempt, or
    // `None` when the operand and the result fit its annotations.
    fn attempt_error(&self, pair: &Pair, attempt: &Attempt) -> Option<String> {
        let (left, right) = pair.types;
        let static_other = match attempt.side {
            Side::Left => right,
            Side::Right => left,
        };
        let owner = &self.program.modules[self.classes.entries[attempt.owner].module].model;
        let caller = format!(
            "{} that can call `{}.{}`",
            pair.subject, self.classes.entries[attempt.concrete].statement.name, attempt.dunder,
        );
        let other = attempt
            .other
            .map_or(static_other, |class| self.program.classes.exact(class));
        let parameter = attempt
            .def
            .parameters
            .iter_non_variadic_params()
            .nth(1)
            .and_then(|parameter| parameter.annotation());
        // An ordinary call passes a `bool` to an `int` parameter, as `convert`
        // does, so the attempt must too.
        let accepts = |param: RustType| {
            param.join(other) == param || (param == RustType::Int && other == RustType::Bool)
        };
        if let Some(annotation) = parameter
            && let Some(ty) = annotation.inferred_type(owner)
            && !self.rust_type(ty).is_ok_and(accepts)
        {
            return Some(format!("{caller} with a type that it does not accept"));
        }
        let ty = attempt
            .def
            .returns
            .as_deref()
            .and_then(|returns| returns.inferred_type(owner))?;
        let Ok(returned) = self.rust_type(ty) else {
            return Some(format!(
                "{caller} and get a type that the expression does not have"
            ));
        };
        if attempt.defers && matches!(returned, RustType::None | RustType::Optional(_)) {
            return Some(format!(
                "`{}` that returns `NotImplemented` and also `None` or an optional value",
                attempt.dunder
            ));
        }
        (pair.result.join(returned) != pair.result)
            .then(|| format!("{caller} and get a type that the expression does not have"))
    }
}

// A pair of operands and the result that the operator gives.
struct Pair {
    // The operation as a message names it, such as "a `+`".
    subject: String,
    types: (RustType, RustType),
    result: RustType,
}
