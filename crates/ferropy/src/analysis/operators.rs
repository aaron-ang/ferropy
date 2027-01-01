//! The methods that a binary operator tries on two operands, in the order that
//! `CPython` tries them, and the operation on built-in types that goes with them.

use std::ptr;

use ruff_python_ast::StmtFunctionDef;

use crate::{
    analysis::{
        classes::{self, Classes},
        dunder::Dunder,
    },
    hir::ops::{HirCmpOp, HirOperator, HirUnaryOp},
    program::Program,
    rust_type::RustType,
};

/// Report whether `op` with a left operand of type `left` formats text, which
/// the emitter does not translate, even when the right operand is an object.
pub(crate) fn formats_text(op: HirOperator, left: RustType) -> bool {
    op == HirOperator::Mod && matches!(left, RustType::String | RustType::Bytes)
}

/// Report whether a parameter of type `param` takes an argument of type
/// `other`, as a call passes it: a `bool` for an `int`, too.
pub(crate) fn accepts(param: RustType, other: RustType) -> bool {
    let int = matches!(param, RustType::Int | RustType::Optional(RustType::Int));
    param.join(other) == param || (int && other == RustType::Bool)
}

/// The operand whose method an attempt calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
}

/// One method that a binary operator calls on an operand.
#[derive(Debug)]
pub(crate) struct Attempt<'a> {
    /// The operand whose method this is, which the call passes as `self`.
    pub(crate) side: Side,
    pub(crate) dunder: Dunder,
    /// The class whose body defines the method.
    pub(crate) owner: usize,
    /// `None` for a method that `dataclass` adds, which takes any value.
    pub(crate) def: Option<&'a StmtFunctionDef>,
    /// The class of the operand that the call passes as `self`.
    pub(crate) concrete: usize,
    /// The class of the other operand, or `None` for a value of another type.
    pub(crate) other: Option<usize>,
    /// Whether the method can return `NotImplemented`, so that Python tries
    /// the next attempt.
    pub(crate) defers: bool,
}

/// The name of the method that `op` calls on its left operand, or on its right
/// operand when `reflected`.
pub(crate) fn method(op: HirOperator, reflected: bool) -> Option<Dunder> {
    let name = if reflected {
        op.reflected_dunder()
    } else {
        op.dunder()
    };
    name.parse().ok()
}

/// An operation that calls methods of its operands, which the emitter and the
/// validation check the same way.
#[derive(Clone, Copy)]
pub(crate) enum Operation {
    Binary(HirOperator),
    Augmented(HirOperator),
    Ordering(HirCmpOp),
}

impl Operation {
    /// The attempts of the operation between operands whose classes are `left`
    /// and `right`, where `None` is an operand of a type that the program does
    /// not define.
    ///
    /// The list ends at the first method that cannot return `NotImplemented`.
    pub(crate) fn attempts<'a, 'db>(
        self,
        program: &Program<'db>,
        classes: &Classes<'a, 'db>,
        left: Option<usize>,
        right: Option<usize>,
    ) -> Vec<Attempt<'a>> {
        match self {
            Self::Binary(op) => binary_attempts(program, classes, op, left, right),
            Self::Augmented(op) => augmented_attempts(program, classes, op, left, right),
            Self::Ordering(op) => ordering_attempts(program, classes, op, left, right),
        }
    }

    /// The methods that objects of the classes `left` and `right` have for the
    /// operation, whatever the earlier ones return: the side, the class of the
    /// object and the method.
    pub(crate) fn candidates(
        self,
        classes: &Classes<'_, '_>,
        left: Option<usize>,
        right: Option<usize>,
    ) -> impl Iterator<Item = (Side, usize, Dunder)> {
        let (forward, reflected) = match self {
            Self::Binary(op) | Self::Augmented(op) => (method(op, false), method(op, true)),
            Self::Ordering(op) => ordering_methods(op).unzip(),
        };
        let in_place = match self {
            Self::Augmented(op) => op.in_place_dunder().parse().ok(),
            Self::Binary(_) | Self::Ordering(_) => None,
        };
        [
            (Side::Left, left, in_place),
            (Side::Left, left, forward),
            (Side::Right, right, reflected),
        ]
        .into_iter()
        .filter_map(|(side, class, dunder)| {
            let (class, dunder) = class.zip(dunder)?;
            classes.defined(class, dunder)?;
            Some((side, class, dunder))
        })
    }

    /// The operation that `CPython` itself performs on operands of the types
    /// `left` and `right`, or `None` when it has none for them. It follows every
    /// attempt unless [`Builtin::precedes`] says otherwise.
    ///
    /// An operand that is an object can only count repetitions, extend a list
    /// or update a dict.
    pub(crate) fn builtin(
        self,
        classes: &Classes<'_, '_>,
        left: RustType,
        right: RustType,
    ) -> Option<Builtin> {
        use HirOperator::{Add, BitAnd, BitOr, BitXor, LShift, Mult, RShift, Sub};

        let (op, in_place) = match self {
            Self::Binary(op) => (op, false),
            Self::Augmented(op) => (op, true),
            Self::Ordering(_) => return None,
        };
        let number = |ty| matches!(ty, RustType::Bool | RustType::Int | RustType::Number);
        let counts = |ty| {
            number(ty)
                || matches!(ty, RustType::Object(class)
                    if classes.defined(class.index, Dunder::Index).is_some())
        };
        Some(match (op, left, right) {
            (Add, RustType::List, _) if in_place => Builtin::ExtendList,
            (Mult, RustType::List, count) if in_place && counts(count) => Builtin::RepeatList,
            (BitOr, RustType::Dict, _) if in_place => Builtin::UpdateDict,
            (BitOr, RustType::Dict, RustType::Dict) => Builtin::MergeDicts,
            (BitOr | BitAnd | BitXor | Sub, set, other) if set.is_set() && other.is_set() => {
                if in_place && set == RustType::Set {
                    Builtin::UpdateSet(op)
                } else {
                    Builtin::CombineSets(op)
                }
            }
            (BitOr | BitAnd | BitXor | Sub, RustType::DictView, _) if !in_place => {
                Builtin::CombineDictView(op, Side::Left)
            }
            (BitOr | BitAnd | BitXor | Sub, _, RustType::DictView) if !in_place => {
                Builtin::CombineDictView(op, Side::Right)
            }
            (Add, _, _) if left == right && left.is_sequence() => Builtin::Concatenate,
            (Mult, sequence, count) if sequence.is_sequence() && counts(count) => {
                Builtin::Repeat(Side::Right)
            }
            (Mult, count, sequence) if counts(count) && sequence.is_sequence() => {
                Builtin::Repeat(Side::Left)
            }
            (BitOr | BitAnd | BitXor | LShift | RShift, _, _) if number(left) && number(right) => {
                Builtin::Bitwise(op)
            }
            _ if op.is_arithmetic() && left.is_numeric() && right.is_numeric() => {
                Builtin::Arithmetic(op)
            }
            _ => return None,
        })
    }
}

/// An operation that `CPython` performs on values of built-in types.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Builtin {
    Arithmetic(HirOperator),
    Bitwise(HirOperator),
    Concatenate,
    /// Repeat a sequence into a new one, where the operand on this side counts.
    Repeat(Side),
    CombineSets(HirOperator),
    CombineDictView(HirOperator, Side),
    MergeDicts,
    /// Update the left operand in place, as only an augmented assignment does.
    UpdateSet(HirOperator),
    UpdateDict,
    ExtendList,
    RepeatList,
}

impl Builtin {
    /// Report whether the operation comes before the reflected method of the
    /// right operand: `dict` defines `__ior__`, while `list` extends and repeats
    /// itself as a sequence, which `CPython` tries after every number method.
    pub(crate) fn precedes(self) -> bool {
        self == Self::UpdateDict
    }
}

// The attempts of `op` between operands of the classes `left` and `right`. An
// operand of another type never handles a value of the program, so it
// contributes no attempt.
fn binary_attempts<'a, 'db>(
    program: &Program<'db>,
    classes: &Classes<'a, 'db>,
    op: HirOperator,
    left: Option<usize>,
    right: Option<usize>,
) -> Vec<Attempt<'a>> {
    let (Some(forward), Some(reflected)) = (method(op, false), method(op, true)) else {
        return Vec::new();
    };
    let order = match (left, right) {
        (Some(a), Some(b)) if overrides(classes, a, b, reflected) => {
            vec![(Side::Right, b, reflected), (Side::Left, a, forward)]
        }
        (Some(a), Some(b)) if a != b => vec![(Side::Left, a, forward), (Side::Right, b, reflected)],
        (Some(a), _) => vec![(Side::Left, a, forward)],
        (None, Some(b)) => vec![(Side::Right, b, reflected)],
        (None, None) => Vec::new(),
    };
    sequence(program, classes, order, left, right)
}

// The attempts of the ordering comparison `op`. The swapped method comes
// first when the right class inherits it from a proper base of the left
// class, and otherwise after the forward one, even for two of one class.
fn ordering_attempts<'a, 'db>(
    program: &Program<'db>,
    classes: &Classes<'a, 'db>,
    op: HirCmpOp,
    left: Option<usize>,
    right: Option<usize>,
) -> Vec<Attempt<'a>> {
    let Some((forward, swapped)) = ordering_methods(op) else {
        return Vec::new();
    };
    let order = match (left, right) {
        (Some(a), Some(b))
            if a != b && classes.line(b).contains(&a) && classes.defined(b, swapped).is_some() =>
        {
            vec![(Side::Right, b, swapped), (Side::Left, a, forward)]
        }
        (Some(a), Some(b)) => vec![(Side::Left, a, forward), (Side::Right, b, swapped)],
        (Some(a), None) => vec![(Side::Left, a, forward)],
        (None, Some(b)) => vec![(Side::Right, b, swapped)],
        (None, None) => Vec::new(),
    };
    sequence(program, classes, order, left, right)
}

// The attempts of the augmented assignment `op=` between operands whose
// classes are `left` and `right`. The left operand's in-place method comes
// first, and the attempts of `op` follow only when that method can return
// `NotImplemented`.
fn augmented_attempts<'a, 'db>(
    program: &Program<'db>,
    classes: &Classes<'a, 'db>,
    op: HirOperator,
    left: Option<usize>,
    right: Option<usize>,
) -> Vec<Attempt<'a>> {
    let mut list = Vec::new();
    let in_place = op.in_place_dunder().parse::<Dunder>().ok();
    if let Some(dunder) = in_place
        && let Some(concrete) = left
        && let Some((owner, def)) = classes.defined(concrete, dunder)
    {
        let defers = classes::defers(program, classes, concrete, owner, def);
        list.push(Attempt {
            side: Side::Left,
            dunder,
            owner,
            def: Some(def),
            concrete,
            other: right,
            defers,
        });
        if !defers {
            return list;
        }
    }
    list.extend(binary_attempts(program, classes, op, left, right));
    list
}

// Look up the methods of `order`, in the order that Python calls them, until
// one cannot return `NotImplemented`.
fn sequence<'a, 'db>(
    program: &Program<'db>,
    classes: &Classes<'a, 'db>,
    order: Vec<(Side, usize, Dunder)>,
    left: Option<usize>,
    right: Option<usize>,
) -> Vec<Attempt<'a>> {
    let mut attempts = Vec::new();
    for (side, concrete, dunder) in order {
        let Some((owner, def)) = classes.method(concrete, dunder) else {
            continue;
        };
        let defers = def.is_none_or(|def| classes::defers(program, classes, concrete, owner, def));
        let other = match side {
            Side::Left => right,
            Side::Right => left,
        };
        attempts.push(Attempt {
            side,
            dunder,
            owner,
            def,
            concrete,
            other,
            defers,
        });
        if !defers {
            break;
        }
    }
    attempts
}

/// The method of the ordering comparison `op`, and the one that the other
/// operand receives for the swapped comparison.
pub(crate) fn ordering_methods(op: HirCmpOp) -> Option<(Dunder, Dunder)> {
    Some(match op {
        HirCmpOp::Lt => (Dunder::Lt, Dunder::Gt),
        HirCmpOp::LtE => (Dunder::Le, Dunder::Ge),
        HirCmpOp::Gt => (Dunder::Gt, Dunder::Lt),
        HirCmpOp::GtE => (Dunder::Ge, Dunder::Le),
        HirCmpOp::Eq
        | HirCmpOp::NotEq
        | HirCmpOp::Is
        | HirCmpOp::IsNot
        | HirCmpOp::In
        | HirCmpOp::NotIn => {
            return None;
        }
    })
}

/// The method that the unary operator `op` calls on its operand, or `None`
/// for `not`, which tests the truth of the operand instead.
pub(crate) fn unary_method(op: HirUnaryOp) -> Option<Dunder> {
    match op {
        HirUnaryOp::USub => Some(Dunder::Neg),
        HirUnaryOp::UAdd => Some(Dunder::Pos),
        HirUnaryOp::Invert => Some(Dunder::Invert),
        HirUnaryOp::Not => None,
    }
}

/// The method that `dunder` calls on an object of the class `concrete`, which
/// is the only attempt of a unary operator or of `abs`. The method cannot
/// return `NotImplemented` to another operand, so the attempt never defers.
pub(crate) fn unary_attempt<'a, 'db>(
    program: &Program<'db>,
    classes: &Classes<'a, 'db>,
    dunder: Dunder,
    concrete: usize,
) -> Option<Attempt<'a>> {
    let (owner, def) = classes.defined(concrete, dunder)?;
    let defers = classes::defers(program, classes, concrete, owner, def);
    Some(Attempt {
        side: Side::Left,
        dunder,
        owner,
        def: Some(def),
        concrete,
        other: None,
        defers,
    })
}

// Report whether the class `right` is a proper subclass of `left` whose
// reflected method is not the one that `left` has, so that Python tries it
// first.
fn overrides(classes: &Classes<'_, '_>, left: usize, right: usize, reflected: Dunder) -> bool {
    if left == right || !classes.line(right).contains(&left) {
        return false;
    }
    match (
        classes.defined(right, reflected),
        classes.defined(left, reflected),
    ) {
        (Some((_, theirs)), Some((_, ours))) => !ptr::eq(theirs, ours),
        (Some(_), None) => true,
        (None, _) => false,
    }
}
