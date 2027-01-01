//! What the clauses of a `try` statement with `except*` have left to handle.

use std::{collections::HashSet, rc::Rc};

use crate::{AnyObject, PyList, PyTuple, Value};

use super::{Exception, ExceptionKind, Repr, Result, group::parts};

/// What the clauses of a `try` statement with `except*` have left to handle.
pub struct Unhandled {
    original: Exception,
    rest: Option<Exception>,
    raised: Vec<Exception>,
}

impl Unhandled {
    /// Start with the exception that the `try` statement is handling.
    #[must_use]
    pub fn new(exception: Exception) -> Self {
        let original = exception.shared();
        Self {
            rest: Some(original.clone()),
            original,
            raised: Vec::new(),
        }
    }

    /// The part of what is left that `matches` selects, which a clause
    /// catches. It leaves the rest of what is left.
    ///
    /// # Errors
    /// Raises what grouping the parts raises. The exceptions that a clause
    /// can see never make it raise.
    pub fn matched(&mut self, matches: impl Fn(&Exception) -> bool) -> Result<Option<Exception>> {
        let Some(rest) = self.rest.clone() else {
            return Ok(None);
        };
        if let Some(group) = rest.group_object() {
            let (found, others) = parts(group, &matches)?;
            self.rest = others;
            return Ok(found);
        }
        if !matches(&rest) {
            return Ok(None);
        }
        self.rest = None;
        Exception::group(
            ExceptionKind::BaseExceptionGroup,
            [
                Value::Str(String::new()),
                Value::Tuple(PyTuple::new(vec![Value::from(rest)])),
            ],
        )
        .map(Some)
    }

    /// Record an exception that a clause raised.
    pub fn raised(&mut self, exception: Exception) {
        self.raised.push(exception.shared());
    }

    /// Raise what is left, merged as `CPython`'s `except*` merges it: the
    /// clauses that re-raise the original's parts give back its shape.
    ///
    /// # Errors
    /// Returns the exception to raise, if anything is left.
    pub fn finish(self) -> Result<()> {
        let Self {
            original,
            rest,
            raised,
        } = self;
        let mut all: Vec<Exception> = raised.into_iter().chain(rest).collect();
        if all.is_empty() {
            return Ok(());
        }
        let Some(group) = original.group_object() else {
            return Err(all.swap_remove(0));
        };
        let mark = group.group().and_then(super::GroupState::mark);
        let cause = group.raisable().and_then(super::Raisable::cause);
        let (again, mut new): (Vec<Exception>, Vec<Exception>) =
            all.into_iter().partition(|exception| {
                exception.group_object().is_some_and(|raised| {
                    let same_mark = match (raised.group().and_then(super::GroupState::mark), &mark)
                    {
                        (Some(raised), Some(mark)) => Rc::ptr_eq(&raised, mark),
                        _ => false,
                    };
                    let raised_cause = raised.raisable().and_then(super::Raisable::cause);
                    same_mark && same_cause(raised_cause, cause.clone())
                })
            });
        if !again.is_empty() {
            let ids = identities(&again);
            let kept = parts(group, &|exception: &Exception| {
                object(exception)
                    .is_some_and(|object| object.group().is_none() && ids.contains(&object.id()))
            })?
            .0;
            new.extend(kept);
        }
        match new.len() {
            0 => Ok(()),
            1 => Err(new.swap_remove(0)),
            _ => {
                let items = new.into_iter().map(Value::from).collect();
                Err(Exception::group(
                    ExceptionKind::BaseExceptionGroup,
                    [Value::Str(String::new()), Value::List(PyList::new(items))],
                )?)
            }
        }
    }
}

fn object(exception: &Exception) -> Option<&AnyObject> {
    match &exception.0 {
        Repr::Object(object) => Some(object),
        _ => None,
    }
}

// Python compares causes by identity, and a missing cause only with another.
fn same_cause(a: Option<Exception>, b: Option<Exception>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => a.same(&b),
        _ => false,
    }
}

// The identities of the exceptions that are not groups, at any depth.
fn identities(exceptions: &[Exception]) -> HashSet<*const ()> {
    let mut ids = HashSet::new();
    let mut pending: Vec<AnyObject> = exceptions
        .iter()
        .filter_map(|exception| object(exception).cloned())
        .collect();
    while let Some(object) = pending.pop() {
        match object.group() {
            Some(group) => pending.extend(group.members()),
            None => {
                ids.insert(object.id());
            }
        }
    }
    ids
}
