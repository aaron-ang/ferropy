//! Generator expressions as lazy iterators of results. A consumer stops at
//! the first error, as an exception ends a generator; the steps after it
//! would still run if it went on. A generator the program stores, returns or
//! passes is a [`Generator`], which ends at that error itself.

use std::cell::RefCell;
use std::iter;
use std::rc::Rc;

use crate::{Result, RuntimeError, Value};

/// The items that one step of a generator expression yields.
pub type Items = Box<dyn Iterator<Item = Result<Value>>>;

/// Run one step of a generator expression, yielding its error as the last item.
pub fn generate(step: impl FnOnce() -> Result<Items>) -> Items {
    step().unwrap_or_else(|error| Box::new(iter::once(Err(error))))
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

/// A generator expression the program stores, returns or passes. Every
/// handle advances the same items, so they are consumed once. An error or
/// the last item finishes the generator.
#[derive(Clone)]
pub struct Generator(Rc<RefCell<Option<Items>>>);

impl Generator {
    /// A generator that yields `items` as handles ask for them.
    #[must_use]
    pub fn new(items: impl Iterator<Item = Result<Value>> + 'static) -> Self {
        Self(Rc::new(RefCell::new(Some(Box::new(items)))))
    }
}

impl Iterator for Generator {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        let Ok(mut items) = self.0.try_borrow_mut() else {
            return Some(Err(RuntimeError::new(
                "ValueError: generator already executing",
            )));
        };
        let item = items.as_mut()?.next();
        if !matches!(item, Some(Ok(_))) {
            *items = None;
        }
        item
    }
}

#[cfg(test)]
mod tests;
