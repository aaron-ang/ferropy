//! Variables that code outside their function reads, as Python's cell
//! objects hold them.

use std::cell::RefCell;
use std::rc::Rc;

use crate::{Result, RuntimeError};

/// A function's variable that a generator or a nested function reads
/// after the function creates it. Every handle shares one binding, so each
/// read sees the latest value the function assigned.
#[derive(Debug)]
pub struct Cell<T>(Rc<RefCell<Option<T>>>);

impl<T> Default for Cell<T> {
    fn default() -> Self {
        Self(Rc::new(RefCell::new(None)))
    }
}

impl<T> Clone for Cell<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> Cell<T> {
    /// A variable bound to `value`.
    #[must_use]
    pub fn new(value: T) -> Self {
        Self(Rc::new(RefCell::new(Some(value))))
    }

    /// Bind the variable to `value`.
    pub fn set(&self, value: T) {
        // The old value drops after the borrow ends.
        let _old = self.0.replace(Some(value));
    }

    /// Unbind the variable, as `del` does.
    pub fn clear(&self) {
        let _old = self.0.take();
    }
}

impl<T: Clone> Cell<T> {
    /// Read the variable `name`.
    ///
    /// # Errors
    ///
    /// Raises `NameError` if the variable is unbound.
    pub fn get(&self, name: &str) -> Result<T> {
        self.0.borrow().clone().ok_or_else(|| {
            RuntimeError::owned(format!(
                "NameError: cannot access free variable '{name}' where it is not \
                 associated with a value in enclosing scope"
            ))
        })
    }
}

#[cfg(test)]
mod tests;
