//! Binary operators with an object of a class of the program as an operand.
//! Python calls the methods of the operands in the order that
//! [`operators::attempts`] gives, and tries the next one only when a method
//! returns `NotImplemented`.

mod builtin;

use anyhow::Result;
use proc_macro2::TokenStream;
use quote::quote;
use ruff_python_ast::{CmpOp, Expr, ExprBinOp, Operator, StmtAugAssign};
use ruff_text_size::{Ranged, TextRange};

use self::builtin::is_count;
use super::{
    Emitter,
    expr::{self, Typed},
    functions, sets,
};
use crate::{
    analysis::{classes::Role, dunder::Dunder, operators, ownership::Operations},
    rust_type::{Receivers, RustType},
};

// An operand of a binary operator and the name of its type in messages.
#[derive(Clone)]
pub(super) struct Operand {
    pub(super) code: TokenStream,
    pub(super) ty: RustType,
    pub(super) name: String,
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
    // A binary operation. An object operand runs the methods of its class.
    pub(super) fn binary_expr(
        &mut self,
        expr: &Expr,
        binary: &ExprBinOp,
        inferred: RustType,
    ) -> Result<Typed> {
        let left = self.expr(&binary.left)?;
        let right = self.expr(&binary.right)?;
        let object = left.1.receivers().is_some() || right.1.receivers().is_some();
        if object && !operators::formats_text(binary.op, left.1) {
            let operation = Operation {
                range: expr.range(),
                kind: operators::Operation::Binary(binary.op),
            };
            let left = self.operator_operand(&binary.left, left);
            let right = self.operator_operand(&binary.right, right);
            return self.object_binary(operation, left, right, inferred);
        }
        self.binary([&binary.left, &binary.right], left, binary.op, right)
    }

    // Emit the update of an augmented assignment whose target holds `left`: the
    // right side, then the operation, whose value the caller stores.
    // A `set` or `list` target updates in place, so every alias sees the
    // change; other targets rebind to the result.
    // An object of a class of the program runs its in-place method, or the
    // methods of the binary operator, and the target keeps its type.
    pub(super) fn augmented(&mut self, assign: &StmtAugAssign, (a, l): Typed) -> Result<Typed> {
        let op = assign.op;
        let operands = [assign.target.as_ref(), assign.value.as_ref()];
        let (b, r) = self.augmented_right(&assign.value, op, l)?;
        if l == RustType::Set
            && r.is_set()
            && let Some(code) = sets::augmented(&a, op, &b)
        {
            return Ok((code, l));
        }
        let update = match op {
            Operator::BitOr if l == RustType::Dict => {
                return self.dict_augmented_union(operands[1], a, (b, r));
            }
            Operator::Add if l == RustType::List && !self.reflects_add(r) => {
                let python = Some(self.python_type(operands[1]));
                let source = self.source_of((b, r), operands[1].range(), python)?;
                quote!(list.extend(#source)?;)
            }
            Operator::Mult if l == RustType::List && is_count(r) => {
                let count = expr::convert((b, r), RustType::Int).expect("a count converts to int");
                quote!(list.repeat_in_place(&#count)?;)
            }
            _ if (l.receivers().is_some() || r.receivers().is_some())
                && !operators::formats_text(op, l) =>
            {
                let operation = Operation {
                    range: operands[0].range().cover(operands[1].range()),
                    kind: operators::Operation::Augmented(op),
                };
                let left = self.operator_operand(operands[0], (a, l));
                let right = self.operator_operand(operands[1], (b, r));
                // A method can return an instance of a subclass of the target's class.
                let result = match l {
                    RustType::Object(class) => self.program.classes.object(class.index),
                    _ => l,
                };
                return self.object_binary(operation, left, right, result);
            }
            _ => return self.binary(operands, (a, l), op, (b, r)),
        };
        let list = Operations::owned(a);
        Ok((
            quote!({
                let list = #list;
                #update
                list
            }),
            l,
        ))
    }

    // The right operand of an augmented assignment. A list or dict takes the
    // items of any iterable, which a `range` has no value for.
    fn augmented_right(&mut self, value: &Expr, op: Operator, left: RustType) -> Result<Typed> {
        if (op == Operator::Add && left == RustType::List)
            || (op == Operator::BitOr && left == RustType::Dict)
        {
            self.iterable(value)
        } else {
            self.expr(value)
        }
    }

    // The operand `expr` evaluates to `value`.
    pub(super) fn operator_operand(&self, expr: &Expr, (code, ty): Typed) -> Operand {
        let name = class_name(ty).map_or_else(|| self.python_type(expr), str::to_owned);
        Operand { code, ty, name }
    }

    // Emit `left OP right`, whose value has the type `result`. Both operands
    // are evaluated, left first, and bound before any method runs.
    pub(super) fn object_binary(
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
        op: CmpOp,
        left: Operand,
        right: Operand,
    ) -> Result<Typed> {
        let operation = Operation {
            range,
            kind: operators::Operation::Ordering(op),
        };
        self.object_binary(operation, left, right, RustType::Bool)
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
        // A last method that cannot defer leaves nothing to repeat.
        let repeated = if attempts.last().is_none_or(|attempt| attempt.defers) {
            match self.extension(operation, left, right)? {
                Some(extended) => Some(extended),
                None => self.repetition(operation, left, right, result)?,
            }
        } else {
            None
        };
        let mut rest =
            repeated.unwrap_or_else(|| Self::operator_error(operation, left, right, result));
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

    // Report whether an object of type `ty` can have an `__radd__`, which Python
    // tries before a list extends itself with the object.
    pub(super) fn reflects_add(&self, ty: RustType) -> bool {
        ty.receivers().is_some_and(|receivers| {
            let mut classes = self.program.classes.concrete(receivers).into_iter();
            classes.any(|class| self.classes.defined(class, Dunder::RAdd).is_some())
        })
    }

    // Extend a list in place with the items of an object, or return `None` for
    // any other operation.
    fn extension(
        &mut self,
        operation: Operation,
        left: &Operand,
        right: &Operand,
    ) -> Result<Option<TokenStream>> {
        if left.ty != RustType::List
            || !matches!(
                operation.kind,
                operators::Operation::Augmented(Operator::Add)
            )
        {
            return Ok(None);
        }
        let (list, object) = (&left.code, &right.code);
        let object = (quote!(#object.clone()), right.ty);
        let source = self.source_of(object, operation.range, Some(right.name.clone()))?;
        Ok(Some(quote!({ #list.extend(#source)?; #list.clone() })))
    }

    // Repeat a sequence by an object, whose `__index__` gives the count, or
    // return `None` for any other pair. `*=` repeats a list in place.
    fn repetition(
        &mut self,
        operation: Operation,
        left: &Operand,
        right: &Operand,
        result: RustType,
    ) -> Result<Option<TokenStream>> {
        let Some(side) = operation.kind.repeats(self.classes, left.ty, right.ty) else {
            return Ok(None);
        };
        let (sequence, count) = match side {
            operators::Side::Left => (right, left),
            operators::Side::Right => (left, right),
        };
        let index = self.object_index(operation.range, (count.code.clone(), count.ty))?;
        let code = &sequence.code;
        let in_place = matches!(operation.kind, operators::Operation::Augmented(_))
            && side == operators::Side::Right
            && sequence.ty == RustType::List;
        let repeated = if in_place {
            quote!({ #code.repeat_in_place(&#index)?; #code.clone() })
        } else {
            let sequence = (code.clone(), sequence.ty);
            builtin::repeat(sequence, (index, RustType::Int), false)
        };
        let value = (repeated, sequence.ty);
        self.converted(value, result, operation.range.start())
            .map(Some)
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
        RustType::None => "NoneType",
        _ => return None,
    })
}
