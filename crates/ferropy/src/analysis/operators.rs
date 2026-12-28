//! The methods that a binary operator tries on two operands, in the order that
//! `CPython` tries them.

use std::ptr;

use ruff_python_ast::{CmpOp, Operator, StmtFunctionDef, UnaryOp};

use crate::{
    analysis::{
        classes::{self, Classes},
        dunder::Dunder,
    },
    program::Program,
    rust_type::RustType,
};

/// Report whether `op` with a left operand of type `left` formats text, which
/// the emitter does not translate, even when the right operand is an object.
pub(crate) fn formats_text(op: Operator, left: RustType) -> bool {
    op == Operator::Mod && matches!(left, RustType::String | RustType::Bytes)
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
    pub(crate) def: &'a StmtFunctionDef,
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
pub(crate) fn method(op: Operator, reflected: bool) -> Option<Dunder> {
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
    Binary(Operator),
    Augmented(Operator),
    Ordering(CmpOp),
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

    /// The side of the object whose `__index__` counts the repetitions of the
    /// sequence on the other side, or `None` when the operation repeats no
    /// sequence. `CPython` repeats it after every attempt gave up.
    pub(crate) fn repeats(
        self,
        classes: &Classes<'_, '_>,
        left: RustType,
        right: RustType,
    ) -> Option<Side> {
        let (Self::Binary(Operator::Mult) | Self::Augmented(Operator::Mult)) = self else {
            return None;
        };
        let (side, class) = match (left, right) {
            (RustType::Object(class), other) if other.is_sequence() => (Side::Left, class),
            (other, RustType::Object(class)) if other.is_sequence() => (Side::Right, class),
            _ => return None,
        };
        classes.defined(class.index, Dunder::Index).map(|_| side)
    }
}

// The attempts of `op` between operands of the classes `left` and `right`. An
// operand of another type never handles a value of the program, so it
// contributes no attempt.
fn binary_attempts<'a, 'db>(
    program: &Program<'db>,
    classes: &Classes<'a, 'db>,
    op: Operator,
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
    op: CmpOp,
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
    op: Operator,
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
            def,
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
        let Some((owner, def)) = classes.defined(concrete, dunder) else {
            continue;
        };
        let defers = classes::defers(program, classes, concrete, owner, def);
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
pub(crate) fn ordering_methods(op: CmpOp) -> Option<(Dunder, Dunder)> {
    Some(match op {
        CmpOp::Lt => (Dunder::Lt, Dunder::Gt),
        CmpOp::LtE => (Dunder::Le, Dunder::Ge),
        CmpOp::Gt => (Dunder::Gt, Dunder::Lt),
        CmpOp::GtE => (Dunder::Ge, Dunder::Le),
        CmpOp::Eq | CmpOp::NotEq | CmpOp::Is | CmpOp::IsNot | CmpOp::In | CmpOp::NotIn => {
            return None;
        }
    })
}

/// The method that the unary operator `op` calls on its operand, or `None`
/// for `not`, which tests the truth of the operand instead.
pub(crate) fn unary_method(op: UnaryOp) -> Option<Dunder> {
    match op {
        UnaryOp::USub => Some(Dunder::Neg),
        UnaryOp::UAdd => Some(Dunder::Pos),
        UnaryOp::Invert => Some(Dunder::Invert),
        UnaryOp::Not => None,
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
        def,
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
