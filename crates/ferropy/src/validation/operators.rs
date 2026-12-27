//! Check the binary operators whose operands include an object of a class the
//! program defines, for every pair of classes that the operands can be.

use ruff_python_ast::{Expr, ExprBinOp, Operator, StmtAugAssign};
use ruff_text_size::{Ranged, TextRange};

use super::Validator;
use crate::{
    analysis::{
        aliases::InferredType,
        operators::{self, Attempt, Side},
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
        self.check_pairs(binary.range(), binary.op, operands, result, false);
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
        self.check_pairs(assign.range(), assign.op, operands, target, true);
    }

    // Report the first attempt, for each pair of classes that the operands can
    // be, that the emitter could not pass an operand to or use the result of.
    fn check_pairs(
        &mut self,
        range: TextRange,
        op: Operator,
        (left_expr, right_expr): (&Expr, &Expr),
        result: RustType,
        augmented: bool,
    ) {
        let (Some(left), Some(right)) =
            (self.operand_type(left_expr), self.operand_type(right_expr))
        else {
            return;
        };
        if !matches!(left, RustType::Object(_)) && !matches!(right, RustType::Object(_))
            || operators::formats_text(op, left)
        {
            return;
        }
        let classes = self.classes;
        let symbol = if augmented {
            format!("{}=", op.as_str())
        } else {
            op.as_str().to_owned()
        };
        for a in self.concrete(left) {
            for b in self.concrete(right) {
                let attempts = if augmented {
                    operators::augmented_attempts(self.program, classes, op, a, b)
                } else {
                    operators::attempts(self.program, classes, op, a, b)
                };
                let pair = Pair {
                    symbol: symbol.clone(),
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
            "a `{}` that can call `{}.{}`",
            pair.symbol, self.classes.entries[attempt.concrete].statement.name, attempt.dunder,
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
    symbol: String,
    types: (RustType, RustType),
    result: RustType,
}
