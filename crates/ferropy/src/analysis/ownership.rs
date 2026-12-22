mod lower;
mod operations;
mod solve;

use std::collections::{HashMap, HashSet};

use ruff_text_size::TextRange;

pub(crate) use operations::Operations;

const UNKNOWN_OBJECT: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Access {
    Shared,
    Exclusive,
}

#[derive(Clone, Debug)]
enum Action {
    Nop,
    Effect,
    Define {
        binding: usize,
    },
    Use {
        binding: usize,
        access: Option<Access>,
        movable: bool,
    },
}

#[derive(Clone, Debug)]
struct Event {
    range: TextRange,
    action: Action,
}

#[derive(Default)]
struct Body {
    events: Vec<Event>,
    bindings: usize,
    objects: Vec<(usize, usize)>,
    aliases: Vec<(usize, usize)>,
    parameters: Vec<usize>,
    edges: Vec<(usize, usize)>,
}

#[derive(Clone, Copy, Debug)]
struct Loan {
    binding: usize,
    access: Access,
    start: usize,
    end: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum Violation {
    InvalidLoan { loan: usize },
    InvalidMove { event: usize },
    Borrow { event: usize, loan: usize },
    Move { event: usize, binding: usize },
}

#[derive(Default)]
struct Analysis {
    moves: HashSet<TextRange>,
}

impl Analysis {
    fn body(body: &Body) -> Self {
        if !body
            .events
            .iter()
            .any(|event| matches!(event.action, Action::Use { movable: true, .. }))
        {
            return Self::default();
        }
        // Native accessors retain no storage loans between operations.
        let baseline = solve::verify(body, &[], &[], true);
        if !baseline.violations.is_empty() {
            return Self::default();
        }
        let mut candidates = HashMap::<_, Vec<_>>::new();
        for (index, event) in body.events.iter().enumerate() {
            if let Action::Use { movable: true, .. } = event.action {
                candidates.entry(event.range).or_default().push(index);
            }
        }
        let moves: Vec<_> = candidates
            .into_values()
            .filter(|uses| {
                uses.iter().all(|&index| {
                    let Action::Use { binding, .. } = body.events[index].action else {
                        unreachable!()
                    };
                    !baseline.live_after(index, binding)
                })
            })
            .flatten()
            .collect();
        if moves.is_empty() {
            return Self::default();
        }
        if !solve::verify(body, &[], &moves, false)
            .violations
            .is_empty()
        {
            return Self::default();
        }
        Self {
            moves: moves
                .into_iter()
                .map(|index| body.events[index].range)
                .collect(),
        }
    }

    fn can_move(&self, range: TextRange) -> bool {
        self.moves.contains(&range)
    }
}

impl Body {
    #[cfg(test)]
    fn loans(&self) -> Vec<Loan> {
        self.events
            .iter()
            .enumerate()
            .filter_map(|(index, event)| {
                let Action::Use {
                    binding,
                    access: Some(access),
                    ..
                } = event.action
                else {
                    return None;
                };
                Some(Loan {
                    binding,
                    access,
                    start: index,
                    end: index,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
