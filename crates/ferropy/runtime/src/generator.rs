//! Generator expressions as lazy iterators of results. A consumer stops at
//! the first error, as an exception ends a generator; the steps after it
//! would still run if it went on. A generator the program stores, returns or
//! passes is a [`Generator`], which ends at that error itself.
//!
//! The body of a function that yields, or of a generator expression that is a
//! [`Generator`], is a future that the generator polls once per item, so rustc
//! builds the state machine that keeps its variables.

mod suspended;

use std::{cell::RefCell, iter, mem, rc::Rc};

use self::suspended::Suspended;
pub use self::suspended::Yields;
use crate::{Exception, ExceptionKind, Result, Value, raise};

/// The items that one step of a generator expression yields.
pub type Items = Box<dyn Iterator<Item = Result<Value>>>;

/// Run one step of a generator expression, yielding its error as the last item.
pub fn generate(step: impl FnOnce() -> Result<Items>) -> Items {
    step().unwrap_or_else(|error| Box::new(iter::once(Err(leaked(error)))))
}

// The error that a generator raises when its body lets `StopIteration` out:
// Python turns it into `RuntimeError`, which keeps the original as its cause.
fn leaked(error: Exception) -> Exception {
    if error.is(ExceptionKind::StopIteration) {
        raise!(RuntimeError, "generator raised StopIteration").caused_by(Some(error))
    } else {
        error
    }
}

/// The single element of a step that reaches the generator's element.
pub fn yielded(value: Value) -> Items {
    Box::new(iter::once(Ok(value)))
}

/// No items, for a step whose condition fails.
pub fn skipped() -> Items {
    Box::new(iter::empty())
}

/// The items of a nested `for` clause.
pub fn chained(items: impl Iterator<Item = Result<Value>> + 'static) -> Items {
    Box::new(items)
}

enum State {
    Items(Items),
    Body(Suspended),
    Finished,
}

/// A generator that the program stores, returns or passes: a generator
/// expression, or a call of a function that yields. Every handle advances the
/// same items, so they are consumed once. An error or the last item finishes
/// the generator.
#[derive(Clone)]
pub struct Generator(Rc<RefCell<State>>);

impl Generator {
    /// A generator that yields `items` as handles ask for them.
    #[must_use]
    pub fn new(items: impl Iterator<Item = Result<Value>> + 'static) -> Self {
        Self::from(State::Items(Box::new(items)))
    }

    /// A generator that runs `body`, which starts when a handle asks for the
    /// first item.
    pub fn suspended<F>(body: impl FnOnce(Yields) -> F) -> Self
    where
        F: Future<Output = Result<()>> + 'static,
    {
        Self::from(State::Body(Suspended::new(body)))
    }

    /// Finish the generator, running the `finally` clauses around the `yield`
    /// where it stopped.
    ///
    /// # Errors
    ///
    /// Raises what those clauses raise, or `RuntimeError` if the generator
    /// yields again. Raises `ValueError` if the generator is running.
    fn close(&self) -> Result<()> {
        let mut state = self.0.try_borrow_mut().map_err(|_| executing())?;
        let result = match &mut *state {
            State::Body(body) => {
                let result = body.close();
                if body.is_open() {
                    return result;
                }
                result
            }
            State::Items(_) | State::Finished => Ok(()),
        };
        let finished = mem::replace(&mut *state, State::Finished);
        // Dropping what the generator holds can run code that asks for it.
        drop(state);
        drop(finished);
        result
    }
}

impl From<State> for Generator {
    fn from(state: State) -> Self {
        Self(Rc::new(RefCell::new(state)))
    }
}

impl Iterator for Generator {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        let Ok(mut state) = self.0.try_borrow_mut() else {
            return Some(Err(executing()));
        };
        let item = match &mut *state {
            State::Items(items) => items.next(),
            State::Body(body) => body.next(),
            State::Finished => return None,
        };
        if !matches!(item, Some(Ok(_))) {
            let finished = mem::replace(&mut *state, State::Finished);
            drop(state);
            drop(finished);
        }
        item
    }
}

fn executing() -> Exception {
    raise!(ValueError, "generator already executing")
}

#[cfg(test)]
mod tests;
