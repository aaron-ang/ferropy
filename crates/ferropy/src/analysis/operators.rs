//! The methods that a binary operator tries on two operands, in the order that
//! `CPython` tries them.

use std::ptr;

use ruff_python_ast::{Operator, StmtFunctionDef};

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

/// The attempts of `op` between operands whose classes are `left` and
/// `right`, where `None` is an operand of a type that the program does not
/// define. An operand of another type never handles a value of the program,
/// so it contributes no attempt.
///
/// The list ends at the first method that cannot return `NotImplemented`.
pub(crate) fn attempts<'a, 'db>(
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
    let mut attempts = Vec::new();
    for (side, concrete, dunder) in order {
        let Some((owner, def)) = classes.defined(concrete, dunder) else {
            continue;
        };
        let module = classes.entries[owner].module;
        let defers = classes::defers(&program.modules[module].model, def);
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
