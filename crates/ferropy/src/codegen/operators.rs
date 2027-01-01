//! Binary operators. Python calls the methods of the operands in the order that
//! [`operators::Operation::attempts`] gives, and tries the next one only when a
//! method returns `NotImplemented`. Values of built-in types have no method that
//! the program defines, so [`operators::Operation::builtin`] names the operation
//! for them, which generated code calls directly.

mod builtin;

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_text_size::TextRange;

use super::{
    Emitter, Unsupported,
    expr::{self, ExprContext, Typed},
    functions,
    operands::Operand as CallOperand,
};
use crate::{
    analysis::{
        classes::Role,
        dunder::Dunder,
        operators::{self, Builtin},
    },
    hir::{
        body::ExprId,
        ops::{HirCmpOp, HirOperator},
    },
    rust_type::{Receivers, RustType},
};

// An operand of a binary operator and the name of its type in messages.
#[derive(Clone)]
pub(super) struct Operand {
    pub(super) code: TokenStream,
    pub(super) ty: RustType,
    pub(super) name: String,
    // The Python type of the source expression, when it has one.
    pub(super) described: Option<String>,
    pub(super) range: Option<TextRange>,
    pub(super) signed_literal: Option<i64>,
}

impl Operand {
    // Another handle of an operand that a variable holds.
    fn shared(&self) -> Self {
        let code = &self.code;
        Self {
            code: quote!(#code.clone()),
            ..self.clone()
        }
    }
}

// The operation of an expression or of an augmented assignment.
#[derive(Clone, Copy)]
pub(super) struct Operation {
    pub(super) range: TextRange,
    pub(super) kind: operators::Operation,
}

impl Operation {
    // The operator as Python writes it in a message.
    fn symbol(self) -> String {
        match self.kind {
            operators::Operation::Binary(op) => op.as_str().to_owned(),
            operators::Operation::Augmented(op) => format!("{}=", op.as_str()),
            operators::Operation::Ordering(op) => op.as_str().to_owned(),
        }
    }
}

impl Emitter<'_, '_> {
    // Emit a binary operation whose value has the type `inferred`.
    pub(super) fn binary(
        &mut self,
        ctx: ExprContext,
        range: TextRange,
        op: HirOperator,
        left_id: ExprId,
        right_id: ExprId,
        inferred: RustType,
    ) -> Result<Typed> {
        let left = self.expr_in(ctx, left_id)?;
        let right = self.expr_in(ctx, right_id)?;
        let operation = Operation {
            range,
            kind: operators::Operation::Binary(op),
        };
        let left = self.operator_operand(&CallOperand::Expr(ctx.ast(left_id)), left);
        let right = self.operator_operand(&CallOperand::Expr(ctx.ast(right_id)), right);
        self.operate(operation, left, right, inferred)
    }

    // Emit the update of an augmented assignment whose target holds `left`: the
    // right side, then the operation, whose value the caller stores.
    pub(super) fn augmented(
        &mut self,
        op: HirOperator,
        target: &CallOperand,
        value: &CallOperand,
        left: Typed,
    ) -> Result<Typed> {
        let right = self.augmented_right(value, op, left.1)?;
        let operation = Operation {
            range: target.range().cover(value.range()),
            kind: operators::Operation::Augmented(op),
        };
        // A method can return an instance of a subclass of the target's class.
        let result = match left.1 {
            RustType::Object(class) => self.program.classes.object(class.index),
            ty => ty,
        };
        let left = self.operator_operand(target, left);
        let right = self.operator_operand(value, right);
        self.operate(operation, left, right, result)
    }

    // The right operand of an augmented assignment. A list or dict takes the
    // items of any iterable, which a `range` has no value for.
    fn augmented_right(
        &mut self,
        value: &CallOperand,
        op: HirOperator,
        left: RustType,
    ) -> Result<Typed> {
        if (op == HirOperator::Add && left == RustType::List)
            || (op == HirOperator::BitOr && left == RustType::Dict)
        {
            self.iterable_operand(value)
        } else {
            self.value_operand(value)
        }
    }

    // The operand `operand` evaluates to `value`.
    pub(super) fn operator_operand(&self, operand: &CallOperand, (code, ty): Typed) -> Operand {
        let described = self.operand_python_type(operand);
        let name = class_name(ty).map_or_else(
            || described.clone().unwrap_or_else(|| "object".to_owned()),
            str::to_owned,
        );
        Operand {
            code,
            ty,
            name,
            described,
            range: operand.source_range(),
            signed_literal: operand.signed_literal(),
        }
    }

    // Emit `left OP right` on two evaluated operands. Values of built-in types
    // use the operation of the runtime, whose operands decide the type of the
    // value. The methods of an object give a value of the type `result`.
    pub(super) fn operate(
        &mut self,
        operation: Operation,
        left: Operand,
        right: Operand,
        result: RustType,
    ) -> Result<Typed> {
        let builtin = operation
            .kind
            .builtin(self.classes, left.ty, right.ty)
            .filter(|&builtin| self.decides(operation, builtin, &left, &right));
        if let Some(builtin) = builtin {
            return self.builtin_operation(operation, builtin, left, right);
        }
        let object = left.ty.receivers().is_some() || right.ty.receivers().is_some();
        if let operators::Operation::Binary(op) | operators::Operation::Augmented(op) =
            operation.kind
            && (!object || operators::formats_text(op, left.ty))
        {
            return Err(Unsupported::operation(
                &operation.range,
                format!(
                    "`{}` between `{}` and `{}`",
                    op.as_str(),
                    self.described(&left),
                    self.described(&right)
                ),
            ));
        }
        self.operator_methods(operation, left, right, result)
    }

    // Report whether no method of the operands runs before `builtin`.
    fn decides(
        &self,
        operation: Operation,
        builtin: Builtin,
        left: &Operand,
        right: &Operand,
    ) -> bool {
        let Some(receivers) = right.ty.receivers() else {
            return left.ty.receivers().is_none();
        };
        // Only a list or a dict takes the items of an object directly. An object
        // that counts is evaluated before its `__index__` runs.
        builtin.precedes()
            || builtin == Builtin::ExtendList
                && self
                    .program
                    .classes
                    .concrete(receivers)
                    .into_iter()
                    .all(|class| {
                        let mut methods =
                            operation.kind.candidates(self.classes, None, Some(class));
                        methods.next().is_none()
                    })
    }

    // The type of an operand in a message about the source.
    fn described(&self, operand: &Operand) -> String {
        operand
            .described
            .clone()
            .unwrap_or_else(|| operand.name.clone())
    }

    // Emit the methods that `left OP right` tries, whose value has the type
    // `result`. Both operands are evaluated, left first, and bound before any
    // method runs.
    fn operator_methods(
        &mut self,
        operation: Operation,
        left: Operand,
        right: Operand,
        result: RustType,
    ) -> Result<Typed> {
        // A method can return a `bool` for an `int`, so it holds the wider type.
        let result = functions::boundary(result);
        let (a, b) = (left.code.clone(), right.code.clone());
        let left = Operand {
            code: quote!(left),
            ..left
        };
        let right = Operand {
            code: quote!(right),
            ..right
        };
        let body = self.left_operand(operation, &left, &right, result)?;
        Ok((quote!({ let (left, right) = (#a, #b); #body }), result))
    }

    // Emit an ordering comparison, `left < right` and the like, where an
    // operand is an object. Its result is a `bool`.
    pub(super) fn object_ordering(
        &mut self,
        range: TextRange,
        op: HirCmpOp,
        left: Operand,
        right: Operand,
    ) -> Result<Typed> {
        let operation = Operation {
            range,
            kind: operators::Operation::Ordering(op),
        };
        self.operator_methods(operation, left, right, RustType::Bool)
    }

    // Emit a unary operator or `abs` on an object: the method of its class,
    // which takes no other operand and returns a value. `label` names the
    // operator in the `TypeError` for a class that lacks the method.
    pub(super) fn object_unary(
        &mut self,
        range: TextRange,
        dunder: Dunder,
        label: &str,
        (code, ty): Typed,
        result: RustType,
    ) -> Result<Typed> {
        let result = functions::boundary(result);
        let Some(receivers) = ty.receivers() else {
            unreachable!("only an object has a method to call")
        };
        self.dispatch(
            range.start(),
            &code,
            receivers,
            |scope, concrete, handle| {
                let Some(attempt) =
                    operators::unary_attempt(scope.program, scope.classes, dunder, concrete)
                else {
                    let name = scope.classes.entries[concrete].statement.name.as_str();
                    return Ok((
                        quote!(rt::object::bad_operand::<#result>(#label, #name)?),
                        result,
                    ));
                };
                let name: &str = dunder.into();
                let Some(sig) = scope.method_signature(attempt.owner, concrete, name, Role::Method)
                else {
                    return scope.undeclared_class(&range, result);
                };
                let called = scope.accessor(range.start(), sig, &handle, concrete, Vec::new())?;
                let called = expr::specialized(called, RustType::Value, result);
                Ok((scope.converted(called, result, range.start())?, result))
            },
        )
    }

    // Dispatch on the left operand, then on the right one.
    fn left_operand(
        &mut self,
        operation: Operation,
        left: &Operand,
        right: &Operand,
        result: RustType,
    ) -> Result<TokenStream> {
        let Some(receivers) = left.ty.receivers() else {
            return self.right_operand(operation, left, right, result);
        };
        // A union's arms all bind `operand_left`, which the right operand's arms
        // would otherwise shadow.
        let extended = match receivers {
            Receivers::Class(class) => class.extended,
            Receivers::Union(_) => true,
        };
        let (value, _) = self.dispatch(
            operation.range.start(),
            &left.code,
            receivers,
            |scope, concrete, handle| {
                // The right operand's arms bind `object` again, so keep this one.
                let (code, bind) = if extended {
                    (quote!(operand_left), quote!(let operand_left = #handle;))
                } else {
                    (handle.clone(), quote!())
                };
                let left = Operand {
                    code,
                    ty: scope.program.classes.exact(concrete),
                    name: scope.classes.entries[concrete].statement.name.to_string(),
                    described: None,
                    range: None,
                    signed_literal: None,
                };
                let body = scope.right_operand(operation, &left, right, result)?;
                Ok((quote!({ #bind #body }), result))
            },
        )?;
        Ok(value)
    }

    // Dispatch on the right operand, then emit the methods for the pair.
    fn right_operand(
        &mut self,
        operation: Operation,
        left: &Operand,
        right: &Operand,
        result: RustType,
    ) -> Result<TokenStream> {
        let Some(receivers) = right.ty.receivers() else {
            return self.attempts_on(operation, left, right, result);
        };
        let (value, _) = self.dispatch(
            operation.range.start(),
            &right.code,
            receivers,
            |scope, concrete, handle| {
                let right = Operand {
                    code: handle,
                    ty: scope.program.classes.exact(concrete),
                    name: scope.classes.entries[concrete].statement.name.to_string(),
                    described: None,
                    range: None,
                    signed_literal: None,
                };
                let body = scope.attempts_on(operation, left, &right, result)?;
                Ok((body, result))
            },
        )?;
        Ok(value)
    }

    // Emit the methods that `op` tries on a pair of operands, from the last
    // one back, so that each one falls through to the next.
    fn attempts_on(
        &mut self,
        operation: Operation,
        left: &Operand,
        right: &Operand,
        result: RustType,
    ) -> Result<TokenStream> {
        let class = |operand: &Operand| match operand.ty {
            RustType::Object(class) => Some(class.index),
            _ => None,
        };
        let (left_class, right_class) = (class(left), class(right));
        let attempts = operation
            .kind
            .attempts(self.program, self.classes, left_class, right_class);
        let range = operation.range;
        let mut calls = Vec::new();
        for attempt in &attempts {
            let (receiver, other) = match attempt.side {
                operators::Side::Left => (left, right),
                operators::Side::Right => (right, left),
            };
            let name: &str = attempt.dunder.into();
            let Some(sig) =
                self.method_signature(attempt.owner, attempt.concrete, name, Role::Method)
            else {
                return Ok(self.undeclared_class(&range, result)?.0);
            };
            let other_code = &other.code;
            let argument = (quote!(#other_code.clone()), other.ty);
            let argument = expr::specialized(argument, RustType::Value, sig.params[1]);
            let called = self.accessor(
                range.start(),
                sig,
                &receiver.code,
                attempt.concrete,
                vec![argument],
            )?;
            calls.push((called, attempt.defers));
        }
        // The built-in operation follows a last method that can defer.
        let builtin = operation
            .kind
            .builtin(self.classes, left.ty, right.ty)
            .filter(|_| attempts.last().is_none_or(|attempt| attempt.defers));
        let mut rest = match builtin {
            Some(builtin) => {
                // A repetition only borrows the operands, but an update gives the
                // list as its value, and an iterator holds its object.
                let (left, right) = match builtin {
                    Builtin::ExtendList => (left.shared(), right.shared()),
                    Builtin::RepeatList => (left.shared(), right.clone()),
                    _ => (left.clone(), right.clone()),
                };
                let value = self.builtin_operation(operation, builtin, left, right)?;
                self.converted(value, result, range.start())?
            }
            None => Self::operator_error(operation, left, right, result),
        };
        for ((code, ty), defers) in calls.into_iter().rev() {
            rest = match ty {
                RustType::Optional(inner) if defers => {
                    let value = expr::specialized((quote!(value), *inner), RustType::Value, result);
                    let value = self.converted(value, result, range.start())?;
                    quote!(match #code { Some(value) => #value, None => #rest })
                }
                _ => {
                    let value = expr::specialized((code, ty), RustType::Value, result);
                    self.converted(value, result, range.start())?
                }
            };
        }
        Ok(rest)
    }

    // Report whether every method that `operation` can call on operands of the
    // types `left` and `right` returns an object of `ty`.
    pub(super) fn keeps_type(
        &mut self,
        operation: Operation,
        left: RustType,
        right: RustType,
        ty: RustType,
    ) -> bool {
        let kept = self.concrete_classes(ty);
        let (lefts, rights) = (self.concrete_classes(left), self.concrete_classes(right));
        let mut attempts = Vec::new();
        for &left in &lefts {
            for &right in &rights {
                attempts.extend(
                    operation
                        .kind
                        .attempts(self.program, self.classes, left, right),
                );
            }
        }
        attempts.into_iter().all(|attempt| {
            let name: &str = attempt.dunder.into();
            let Some(sig) =
                self.method_signature(attempt.owner, attempt.concrete, name, Role::Method)
            else {
                return true;
            };
            let returned = match sig.returns {
                RustType::Optional(inner) if attempt.defers => *inner,
                returned => returned,
            };
            self.concrete_classes(returned)
                .iter()
                .all(|class| class.is_some() && kept.contains(class))
        })
    }

    // The classes that a value of type `ty` can have, or `None` alone for a
    // value that is not an object.
    fn concrete_classes(&self, ty: RustType) -> Vec<Option<usize>> {
        ty.receivers().map_or_else(
            || vec![None],
            |receivers| {
                let classes = self.program.classes.concrete(receivers);
                classes.into_iter().map(Some).collect()
            },
        )
    }

    // The `TypeError` for when no method gives a value.
    fn operator_error(
        operation: Operation,
        left: &Operand,
        right: &Operand,
        result: RustType,
    ) -> TokenStream {
        let symbol = operation.symbol();
        let (left, right) = (left.name.as_str(), right.name.as_str());
        if matches!(operation.kind, operators::Operation::Ordering(_)) {
            quote!(rt::object::unordered::<#result>(#symbol, #left, #right)?)
        } else {
            quote!(rt::object::unsupported_operands::<#result>(#symbol, #left, #right)?)
        }
    }
}

// The name of the class of every value of the static type `ty`, as
// `type(value).__name__` gives it. `None` for a type that does not fix one,
// such as a union or an object, whose class the program decides.
fn class_name(ty: RustType) -> Option<&'static str> {
    Some(match ty {
        RustType::Bool => "bool",
        RustType::Int => "int",
        RustType::F64 => "float",
        RustType::Complex => "complex",
        RustType::String => "str",
        RustType::Bytes => "bytes",
        RustType::List => "list",
        RustType::Dict => "dict",
        RustType::Tuple => "tuple",
        RustType::Set => "set",
        RustType::FrozenSet => "frozenset",
        RustType::Slice => "slice",
        RustType::None => "NoneType",
        _ => return None,
    })
}
