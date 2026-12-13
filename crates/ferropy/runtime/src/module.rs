//! Module state for programs that span several Python modules.
//!
//! Python runs a module's top-level code once, on its first import, and keeps
//! the module's names in its namespace. A generated module keeps each name in
//! a thread-local [`Global`] and guards its initializer with a [`Module`].

use std::{
    cell::{Cell, RefCell},
    thread::LocalKey,
};

use crate::{Result, RuntimeError};

/// Whether a module's initializer has started.
///
/// Python adds a module to `sys.modules` before it runs the module's code, so
/// an import cycle finds the partly initialized module instead of running it
/// again. Like each [`Global`], the flag is thread-local, so a thread that
/// runs the program initializes its own module state.
#[derive(Debug, Default)]
pub struct Module(Cell<bool>);

impl Module {
    /// A module whose initializer has not started.
    #[must_use]
    pub const fn new() -> Self {
        Self(Cell::new(false))
    }

    /// Mark the initializer as started, and report whether this call started it.
    #[must_use]
    pub fn start(key: &'static LocalKey<Self>) -> bool {
        key.with(|module| !module.0.replace(true))
    }
}

/// A module-level name, unbound until the module's code assigns it.
#[derive(Debug)]
pub struct Global<T>(RefCell<Option<T>>);

impl<T> Default for Global<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Global<T> {
    /// An unbound name.
    #[must_use]
    pub const fn new() -> Self {
        Self(RefCell::new(None))
    }
}

impl<T: Clone + 'static> Global<T> {
    /// Bind the name to `value`. The caller evaluates `value` first, so
    /// reading the name while computing it is allowed.
    pub fn store(key: &'static LocalKey<Self>, value: T) {
        key.with(|global| *global.0.borrow_mut() = Some(value));
    }

    fn load(key: &'static LocalKey<Self>) -> Option<T> {
        key.with(|global| global.0.borrow().clone())
    }

    /// Read the name from code in its own module.
    ///
    /// # Errors
    ///
    /// Raises `NameError` if the module has not assigned the name yet.
    pub fn name(key: &'static LocalKey<Self>, name: &str) -> Result<T> {
        Self::load(key)
            .ok_or_else(|| RuntimeError::owned(format!("NameError: name '{name}' is not defined")))
    }

    /// Read the name as an attribute of its module, as `module.name` does.
    ///
    /// # Errors
    ///
    /// Raises `AttributeError` if the module has not assigned the name.
    pub fn attribute(key: &'static LocalKey<Self>, module: &str, name: &str) -> Result<T> {
        Self::load(key).ok_or_else(|| {
            RuntimeError::owned(format!(
                "AttributeError: module '{module}' has no attribute '{name}'"
            ))
        })
    }

    /// Read the name for `from module import name`.
    ///
    /// # Errors
    ///
    /// Raises `ImportError` if the module has not assigned the name.
    pub fn import(key: &'static LocalKey<Self>, module: &str, name: &str) -> Result<T> {
        Self::load(key).ok_or_else(|| {
            RuntimeError::owned(format!(
                "ImportError: cannot import name '{name}' from '{module}'"
            ))
        })
    }
}
