mod lower;
mod operations;
#[cfg(test)]
mod solve;

use std::collections::{HashMap, HashSet};

use ruff_text_size::TextRange;

pub(crate) use operations::Operations;

pub(crate) const UNKNOWN_OBJECT: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    Shared,
    #[cfg_attr(not(test), expect(dead_code, reason = "only loan checks use it"))]
    Exclusive,
}

#[derive(Clone, Debug)]
pub(crate) enum Action {
    Nop,
    Effect,
    Define {
        binding: usize,
    },
    Use {
        binding: usize,
        #[cfg_attr(not(test), expect(dead_code, reason = "only loan checks use it"))]
        access: Option<Access>,
        movable: bool,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct Event {
    pub(crate) range: TextRange,
    pub(crate) action: Action,
}

#[derive(Default)]
pub(crate) struct Body {
    pub(crate) events: Vec<Event>,
    pub(crate) bindings: usize,
    pub(crate) objects: Vec<(usize, usize)>,
    pub(crate) aliases: Vec<(usize, usize)>,
    pub(crate) parameters: Vec<usize>,
    pub(crate) edges: Vec<(usize, usize)>,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug)]
struct Loan {
    binding: usize,
    access: Access,
    start: usize,
    end: usize,
}

#[cfg(test)]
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

    fn can_move(&self, range: TextRange) -> bool {
        self.moves.contains(&range)
    }
}

impl Body {
    /// For each event, whether the binding it uses may be used again before a
    /// definition, or `None` if a binding may be used before its first one.
    ///
    /// Each binding is followed backwards from its uses, so the cost is the
    /// total length of the live ranges.
    pub(crate) fn read_later(&self) -> Option<Vec<bool>> {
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

#[cfg(test)]
pub(crate) fn verify_liveness(body: &Body) {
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
