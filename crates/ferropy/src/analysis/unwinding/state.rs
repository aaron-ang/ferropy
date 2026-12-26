//! Track what each variable can hold where paths split and join.

use std::mem;

use ty_python_semantic::types::Type;

/// What a variable can hold.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Held<'db> {
    // A value of the type.
    Type(Type<'db>),
    // The value from before the scope started.
    Initial,
    // Any value of the variable's representation.
    Any,
}

#[derive(Clone, Default, PartialEq)]
pub(super) struct Value<'db> {
    // From the paths that ty follows too.
    pub(super) known: Vec<Held<'db>>,
    // From the paths that ty ignores.
    pub(super) ignored: Vec<Held<'db>>,
}

impl Value<'_> {
    pub(super) fn ignore(&mut self) {
        let known = mem::take(&mut self.known);
        merge(&mut self.ignored, known);
    }
}

/// The value of each place, by its index.
pub(super) type State<'db> = Vec<Value<'db>>;

pub(super) fn merge<'db>(into: &mut Vec<Held<'db>>, from: impl IntoIterator<Item = Held<'db>>) {
    for held in from {
        if !into.contains(&held) {
            into.push(held);
        }
    }
}

pub(super) fn join<'db>(into: &mut Option<State<'db>>, from: Option<State<'db>>) {
    let Some(from) = from else { return };
    let Some(into) = into else {
        *into = Some(from);
        return;
    };
    for (into, from) in into.iter_mut().zip(from) {
        merge(&mut into.known, from.known);
        merge(&mut into.ignored, from.ignored);
    }
}

pub(super) fn ignored(mut state: Option<State>) -> Option<State> {
    state.iter_mut().flatten().for_each(Value::ignore);
    state
}

/// Where an exception or a jump can go, the innermost last.
pub(super) enum Target<'db> {
    Loop {
        breaks: Option<State<'db>>,
        continues: Option<State<'db>>,
    },
    Handlers(Handlers<'db>),
    Finally(Finally<'db>),
}

#[derive(Default)]
pub(super) struct Handlers<'db> {
    pub(super) any: Option<State<'db>>,
    // From where only a `ValueError` can leave.
    pub(super) value_error: Option<State<'db>>,
    // Whether ty ignores one of the paths.
    pub(super) unseen: bool,
    pub(super) unseen_value_error: bool,
    pub(super) catches_all: bool,
    // The last state that entered, which would add nothing again.
    pub(super) version: Option<usize>,
}

#[derive(Default)]
pub(super) struct Finally<'db> {
    pub(super) raised: Option<State<'db>>,
    // From where ty records no exception, or only a `ValueError` can leave.
    pub(super) unseen: Option<State<'db>>,
    pub(super) unseen_value_error: Option<State<'db>>,
    // From a `raise` statement.
    pub(super) raises: Option<State<'db>>,
    pub(super) returns: Option<State<'db>>,
    pub(super) breaks: Option<State<'db>>,
    pub(super) continues: Option<State<'db>>,
    pub(super) version: Option<usize>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Raise {
    Seen,
    Statement,
    Unseen,
    UnseenValueError,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Jump {
    Break,
    Continue,
    Return,
}
