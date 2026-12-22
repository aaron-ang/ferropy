//! Generator expressions consumed where they are written, as lazy iterators
//! of results. A consumer stops at the first error, as an exception ends a
//! generator; the steps after it would still run if it went on.

use std::iter;

use crate::{Result, Value};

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

#[cfg(test)]
mod tests;
