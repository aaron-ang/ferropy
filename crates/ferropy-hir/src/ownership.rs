mod lower;
mod operations;
#[cfg(any(test, feature = "verify-liveness"))]
mod solve;

use std::collections::{HashMap, HashSet};

use crate::span::Span;

pub use operations::Operations;

pub const UNKNOWN_OBJECT: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    Shared,
    #[cfg_attr(
        not(any(test, feature = "verify-liveness")),
        expect(dead_code, reason = "only loan checks use it")
    )]
    Exclusive,
}

#[derive(Clone, Debug)]
pub enum Action {
    Nop,
    Effect,
    Define {
        binding: usize,
    },
    Use {
        binding: usize,
        #[cfg_attr(
            not(any(test, feature = "verify-liveness")),
            expect(dead_code, reason = "only loan checks use it")
        )]
        access: Option<Access>,
        movable: bool,
    },
}

#[derive(Clone, Debug)]
pub struct Event {
    pub range: Span,
    pub action: Action,
}

#[derive(Default)]
pub struct Body {
    pub events: Vec<Event>,
    pub bindings: usize,
    pub objects: Vec<(usize, usize)>,
    pub aliases: Vec<(usize, usize)>,
    pub parameters: Vec<usize>,
    pub edges: Vec<(usize, usize)>,
}

#[cfg(any(test, feature = "verify-liveness"))]
#[derive(Clone, Copy, Debug)]
struct Loan {
    binding: usize,
    access: Access,
    start: usize,
    end: usize,
}

#[cfg(any(test, feature = "verify-liveness"))]
#[derive(Debug, PartialEq, Eq)]
enum Violation {
    InvalidLoan { loan: usize },
    InvalidMove { event: usize },
    Borrow { event: usize, loan: usize },
    Move { event: usize, binding: usize },
}

#[derive(Default)]
struct Analysis {
    moves: HashSet<Span>,
}

impl Analysis {
    fn body(body: &Body) -> Self {
        let Some(read_later) = body.read_later() else {
            return Self::default();
        };
        let mut moves = HashMap::new();
        for (event, read_later) in body.events.iter().zip(read_later) {
            if let Action::Use { movable: true, .. } = event.action {
                *moves.entry(event.range).or_insert(true) &= !read_later;
            }
        }
        Self {
            moves: moves
                .into_iter()
                .filter_map(|(range, last)| last.then_some(range))
                .collect(),
        }
    }

    fn can_move(&self, range: Span) -> bool {
        self.moves.contains(&range)
    }
}

impl Body {
    /// For each event, whether the binding it uses may be used again before a
    /// definition, or `None` if a binding may be used before its first one.
    ///
    /// Each binding is followed backwards from its uses, so the cost is the
    /// total length of the live ranges.
    #[must_use]
    pub fn read_later(&self) -> Option<Vec<bool>> {
        let mut predecessors = vec![Vec::new(); self.events.len()];
        for &(from, to) in &self.edges {
            predecessors[to].push(from);
        }
        let mut uses = vec![Vec::new(); self.bindings];
        for (index, event) in self.events.iter().enumerate() {
            if let Action::Use { binding, .. } = event.action {
                uses[binding].push(index);
            }
        }
        let mut read_later = vec![false; self.events.len()];
        let mut live = vec![None; self.events.len()];
        for (current, mut pending) in uses.into_iter().enumerate() {
            for &index in &pending {
                live[index] = Some(current);
            }
            while let Some(index) = pending.pop() {
                if index == 0 && !self.parameters.contains(&current) {
                    return None;
                }
                for &before in &predecessors[index] {
                    match self.events[before].action {
                        Action::Define { binding } if binding == current => continue,
                        Action::Use { binding, .. } if binding == current => {
                            read_later[before] = true;
                        }
                        _ => {}
                    }
                    if live[before] != Some(current) {
                        live[before] = Some(current);
                        pending.push(before);
                    }
                }
            }
        }
        Some(read_later)
    }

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

/// Cross-check [`Body::read_later`] against Polonius liveness.
///
/// # Panics
///
/// Panics if liveness disagrees with Polonius.
#[cfg(any(test, feature = "verify-liveness"))]
pub fn verify_liveness(body: &Body) {
    let expected = solve::verify(body, &[], &[], true);
    let read_later = body.read_later();
    assert_eq!(read_later.is_some(), expected.violations.is_empty());
    for (index, read_later) in read_later.into_iter().flatten().enumerate() {
        if let Action::Use { binding, .. } = body.events[index].action {
            assert_eq!(read_later, expected.live_after(index, binding), "{index}");
        }
    }
}

#[cfg(test)]
mod tests;
