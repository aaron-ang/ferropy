use std::{cmp::Ordering, collections::BTreeSet};

use ruff_text_size::TextRange;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Effect {
    Thread,
    Process,
    Suspend,
    Unknown,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Cause {
    Primitive(&'static str),
    OpaqueCall,
    DynamicBinding,
    Attribute,
    Protocol,
    Lifetime,
    Import,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Origin {
    pub(crate) module: usize,
    pub(crate) range: TextRange,
    pub(crate) effect: Effect,
    pub(crate) cause: Cause,
}
impl Ord for Origin {
    fn cmp(&self, other: &Self) -> Ordering {
        (
            self.module,
            self.range.start(),
            self.range.end(),
            self.effect,
            self.cause,
        )
            .cmp(&(
                other.module,
                other.range.start(),
                other.range.end(),
                other.effect,
                other.cause,
            ))
    }
}
impl PartialOrd for Origin {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Phase {
    Immediate,
    Awaited,
    Iterated,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Invocation {
    Direct,
    Scheduled,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Argument {
    Position(usize),
    Keyword(&'static str),
    Parameter { position: usize, name: &'static str },
    Receiver,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Callback {
    pub argument: Argument,
    pub phase: Phase,
    pub invocation: Invocation,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum ResultKind {
    Plain,
    Unknown,
    Deferred(Phase),
    Retained,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Summary {
    pub phase: Phase,
    pub effects: &'static [Effect],
    pub callbacks: &'static [Callback],
    pub retains: &'static [Argument],
    pub result: ResultKind,
    pub complete: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Value {
    Plain,
    Unknown,
    Function(usize, usize),
    BoundFunction(usize, usize, usize),
    Deferred(usize, Phase),
    External(String, String),
    BoundExternal(String, String, usize),
    UnboundExternal(String, String),
    Retained(usize),
}
pub(super) type Values = BTreeSet<Value>;
