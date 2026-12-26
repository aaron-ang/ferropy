//! Module state for programs that span several Python modules.
//!
//! Python runs a module's top-level code once, on its first import, and keeps
//! the module's names in its namespace. A generated module keeps each name in
//! a thread-local [`Global`] and guards its initializer with a [`Module`].

use std::{
    cell::{Cell, RefCell},
    sync::OnceLock,
    thread::{self, LocalKey, ThreadId},
};

use crate::{Missing, Python, Result, RuntimeError, strings};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    New,
    Running,
    Done,
}

/// Whether a module's initializer has started.
///
/// Python adds a module to `sys.modules` before it runs the module's code, so
/// an import cycle finds the partly initialized module instead of running it
/// again. Like each [`Global`], the flag is thread-local, so a thread that
/// runs the program initializes its own module state.
#[derive(Debug, Default)]
pub struct Module(Cell<State>);

impl Module {
    /// A module whose initializer has not started.
    #[must_use]
    pub const fn new() -> Self {
        Self(Cell::new(State::New))
    }

    /// Mark the initializer as started, and report whether this call started it.
    #[must_use]
    pub fn start(key: &'static LocalKey<Self>) -> bool {
        key.with(|module| {
            if module.0.get() != State::New {
                return false;
            }
            module.0.set(State::Running);
            true
        })
    }

    /// Mark a successful initialization complete.
    pub fn finish(key: &'static LocalKey<Self>) {
        key.with(|module| module.0.set(State::Done));
    }

    /// Mark the initializer as not started after it raised. Python drops
    /// such a module from `sys.modules`, so the next import runs it again.
    pub fn fail(key: &'static LocalKey<Self>) {
        key.with(|module| module.0.set(State::New));
    }

    /// Whether an import can see a partially initialized namespace.
    #[must_use]
    pub fn running(key: &'static LocalKey<Self>) -> bool {
        key.with(|module| module.0.get() == State::Running)
    }

    /// Check that import machinery has attached a submodule to its package.
    ///
    /// # Errors
    /// Raises `AttributeError` when a circular import reads it too early.
    pub fn submodule(key: &'static LocalKey<Self>, package: &str, name: &str) -> Result<()> {
        if Self::running(key) {
            return Err(RuntimeError::owned(format!(
                "AttributeError: cannot access submodule '{name}' of module '{package}' (most likely due to a circular import)"
            )));
        }
        Ok(())
    }

    /// Read a module attribute that can be reached by a circular import.
    ///
    /// # Errors
    /// Raises `AttributeError` for a missing attribute, with the source path
    /// and the shadowing hint used by the selected Python release.
    pub fn attribute<T: Clone + 'static>(
        key: &'static LocalKey<Self>,
        global: &'static LocalKey<Global<T>>,
        module: &str,
        name: &str,
        origin: &str,
        python: Python,
    ) -> Result<T> {
        if !Self::running(key) {
            return Global::attribute(global, module, name);
        }
        Global::load(global).ok_or_else(|| {
            let missing = format!("has no attribute '{name}'");
            if python >= Python::V3_13 && !module.contains('.') {
                return shadowing(&format!("AttributeError: module '{module}' {missing}"), &format!("'{origin}'"));
            }
            let source = if python >= Python::V3_13 {
                format!(" from '{origin}'")
            } else {
                String::new()
            };
            RuntimeError::owned(format!(
                "AttributeError: partially initialized module '{module}'{source} {missing} (most likely due to a circular import)"
            ))
        })
    }

    /// Read a name for a potentially circular `from` import.
    ///
    /// # Errors
    /// Raises `ImportError` if the requested binding does not exist yet.
    pub fn import<T: Clone + 'static>(
        key: &'static LocalKey<Self>,
        global: &'static LocalKey<Global<T>>,
        module: &str,
        name: &str,
        origin: &str,
        python: Python,
    ) -> Result<T> {
        if !Self::running(key) {
            return Global::import(global, module, name, origin);
        }
        Global::load(global).ok_or_else(|| {
            let missing = format!("ImportError: cannot import name '{name}' from");
            if python >= Python::V3_13 && !module.contains('.') {
                // ImportError uses repr(origin), while AttributeError quotes the raw path.
                return shadowing(&format!("{missing} '{module}'"), &strings::repr(origin));
            }
            RuntimeError::owned(format!(
                "{missing} partially initialized module '{module}' (most likely due to a circular import) ({origin})"
            ))
        })
    }
}

// From 3.13, CPython points out that a module in the script directory
// can shadow an installed library. A nested submodule cannot do so.
fn shadowing(message: &str, quoted_origin: &str) -> RuntimeError {
    RuntimeError::owned(format!(
        "{message} (consider renaming {quoted_origin} if it has the same name as a library you intended to import)"
    ))
}

/// The thread that owns a library's module state.
///
/// Module state is thread-local, so a second thread would rerun every
/// module's code with its own names, which Python never does. A library
/// serves only the first thread that calls it.
#[derive(Debug, Default)]
pub struct Owner(OnceLock<ThreadId>);

impl Owner {
    /// A library no thread has called yet.
    #[must_use]
    pub const fn new() -> Self {
        Self(OnceLock::new())
    }

    /// Claim the library for the calling thread if no thread has yet.
    ///
    /// # Errors
    ///
    /// Raises `RuntimeError` if another thread called the library first.
    pub fn enter(&self) -> Result<()> {
        let current = thread::current().id();
        if *self.0.get_or_init(|| current) == current {
            Ok(())
        } else {
            Err(RuntimeError::new(
                "RuntimeError: the library was first called from another thread, \
                 and its module state belongs to that thread",
            ))
        }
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

    /// Whether the module has bound the name.
    #[must_use]
    pub fn bound(key: &'static LocalKey<Self>) -> bool {
        key.with(|global| global.0.borrow().is_some())
    }

    /// Unbind the name, as a module whose code runs again starts with an
    /// empty namespace.
    pub fn clear(key: &'static LocalKey<Self>) {
        key.with(|global| *global.0.borrow_mut() = None);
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

    /// Read a value that the module's code always stores before any code
    /// reads it, such as a default that a `def` evaluates for its calls.
    ///
    /// # Panics
    ///
    /// Panics if the module has not stored the value, which the compiler
    /// rules out.
    #[must_use]
    pub fn get(key: &'static LocalKey<Self>) -> T {
        Self::load(key).expect("the module stores the value before any code reads it")
    }

    /// Read the name from code in its own module, where `missing` describes
    /// the read for the hint the error carries on `python`.
    ///
    /// # Errors
    ///
    /// Raises `NameError` if the module has not assigned the name yet.
    pub fn name(key: &'static LocalKey<Self>, missing: &Missing, python: Python) -> Result<T> {
        Self::load(key).ok_or_else(|| {
            RuntimeError::owned(format!(
                "NameError: name '{}' is not defined{}",
                missing.name,
                missing.hint(python)
            ))
        })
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

    /// Read the name for `from module import name`, where `origin` is the
    /// path of the module's file.
    ///
    /// # Errors
    ///
    /// Raises `ImportError` if the module has not assigned the name.
    pub fn import(
        key: &'static LocalKey<Self>,
        module: &str,
        name: &str,
        origin: &str,
    ) -> Result<T> {
        Self::load(key).ok_or_else(|| {
            RuntimeError::owned(format!(
                "ImportError: cannot import name '{name}' from '{module}' ({origin})"
            ))
        })
    }
}
