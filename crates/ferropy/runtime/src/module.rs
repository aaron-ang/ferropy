//! Module state for programs that span several Python modules.
//!
//! Python runs a module's top-level code once, on its first import, and keeps
//! the module's names in its namespace. A generated module keeps each name in
//! a thread-local [`Global`] and guards its initializer with a [`Module`].

use std::{
    cell::{Cell, RefCell},
    fmt::{self, Debug, Formatter},
    mem::{self, ManuallyDrop},
    sync::OnceLock,
    thread::{self, LocalKey, ThreadId},
};

use crate::{Result, raise};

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

    /// Whether the module's initializer has started or finished, as a module
    /// present in `sys.modules`.
    #[must_use]
    pub fn loaded(key: &'static LocalKey<Self>) -> bool {
        key.with(|module| module.0.get() != State::New)
    }

    /// Check that import machinery has attached a submodule to its package.
    ///
    /// # Errors
    /// Raises `AttributeError` when a circular import reads it too early.
    pub fn submodule(key: &'static LocalKey<Self>, package: &str, name: &str) -> Result<()> {
        if Self::running(key) {
            return Err(raise!(
                AttributeError,
                "module '{package}' has no attribute '{name}'"
            ));
        }
        Ok(())
    }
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
            Err(raise!(
                RuntimeError,
                "the library was first called from another thread, \
                 and its module state belongs to that thread"
            ))
        }
    }
}

enum Slot<T> {
    Unbound,
    Bound(ManuallyDrop<T>),
    Lazy(fn() -> Result<T>),
}

impl<T: Debug> Debug for Slot<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unbound => f.write_str("Unbound"),
            Self::Bound(value) => f.debug_tuple("Bound").field(value).finish(),
            Self::Lazy(_) => f.write_str("Lazy(..)"),
        }
    }
}

/// A module-level name, unbound until the module's code assigns it.
///
/// The value a name holds when its thread ends is never dropped, since code
/// that this runs could read names that are already gone. Python does not
/// promise to call `__del__` at exit either.
#[derive(Debug)]
pub struct Global<T>(RefCell<Slot<T>>);

impl<T> Default for Global<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Global<T> {
    /// An unbound name.
    #[must_use]
    pub const fn new() -> Self {
        Self(RefCell::new(Slot::Unbound))
    }

    /// Unbind the name, as a module whose code runs again starts with an
    /// empty namespace.
    pub fn clear(key: &'static LocalKey<Self>) {
        // The old value drops outside the access, since dropping it can run
        // code that reads the name again.
        let old = key.with(|global| mem::replace(&mut *global.0.borrow_mut(), Slot::Unbound));
        if let Slot::Bound(value) = old {
            drop(ManuallyDrop::into_inner(value));
        }
    }

    /// Delete the name, raising `NameError` if it is unbound, without running
    /// a pending lazy import.
    ///
    /// # Errors
    ///
    /// Raises `NameError` if the name is currently unbound.
    pub fn delete(key: &'static LocalKey<Self>, name: &str) -> Result<()> {
        let old = key.with(|global| mem::replace(&mut *global.0.borrow_mut(), Slot::Unbound));
        match old {
            Slot::Unbound => Err(raise!(NameError, "name '{name}' is not defined")),
            Slot::Bound(value) => {
                drop(ManuallyDrop::into_inner(value));
                Ok(())
            }
            Slot::Lazy(_) => Ok(()),
        }
    }

    /// Bind the name to a lazy import resolver that runs on first read.
    pub fn store_lazy(key: &'static LocalKey<Self>, resolve: fn() -> Result<T>) {
        let old = key.with(|global| mem::replace(&mut *global.0.borrow_mut(), Slot::Lazy(resolve)));
        if let Slot::Bound(value) = old {
            drop(ManuallyDrop::into_inner(value));
        }
    }
}

/// Unbinds a name when an `except` clause that binds it ends, however
/// control leaves the clause.
#[derive(Debug)]
pub struct Unbind<F: FnMut()>(pub F);

impl<F: FnMut()> Drop for Unbind<F> {
    fn drop(&mut self) {
        (self.0)();
    }
}

impl<T: Clone + 'static> Global<T> {
    /// Bind the name to `value`. The caller evaluates `value` first, so
    /// reading the name while computing it is allowed.
    pub fn store(key: &'static LocalKey<Self>, value: T) {
        // As in `clear`, the old value drops outside the access.
        let old = key.with(|global| {
            mem::replace(
                &mut *global.0.borrow_mut(),
                Slot::Bound(ManuallyDrop::new(value)),
            )
        });
        if let Slot::Bound(value) = old {
            drop(ManuallyDrop::into_inner(value));
        }
    }

    /// Read an already-bound value without running a pending lazy import.
    #[must_use]
    pub fn try_bound(key: &'static LocalKey<Self>) -> Option<T> {
        key.with(|global| match &*global.0.borrow() {
            Slot::Bound(value) => Some((**value).clone()),
            Slot::Unbound | Slot::Lazy(_) => None,
        })
    }

    fn load(key: &'static LocalKey<Self>) -> Result<Option<T>> {
        let state = key.with(|global| match &*global.0.borrow() {
            Slot::Bound(value) => Ok(Some((**value).clone())),
            Slot::Unbound => Ok(None),
            Slot::Lazy(resolve) => Err(*resolve),
        });
        match state {
            Ok(value) => Ok(value),
            Err(resolve) => {
                // Run the resolver outside any borrow of `Global`.
                let value = resolve()?;
                // Replace the slot only if it is still lazy, preserving any
                // rebind or delete that happened while the resolver ran.
                let old = key.with(|global| {
                    let mut slot = global.0.borrow_mut();
                    if matches!(*slot, Slot::Lazy(_)) {
                        Some(mem::replace(
                            &mut *slot,
                            Slot::Bound(ManuallyDrop::new(value.clone())),
                        ))
                    } else {
                        None
                    }
                });
                if let Some(Slot::Bound(old)) = old {
                    drop(ManuallyDrop::into_inner(old));
                }
                Ok(Some(value))
            }
        }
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
        Self::try_bound(key).expect("the module stores the value before any code reads it")
    }

    /// Read the value, which the first read makes with `make`.
    pub fn cached(key: &'static LocalKey<Self>, make: impl FnOnce() -> T) -> T {
        Self::try_bound(key).unwrap_or_else(|| {
            let value = make();
            Self::store(key, value.clone());
            value
        })
    }

    /// Read the name from code in its own module.
    ///
    /// # Errors
    ///
    /// Raises `NameError` if the module has not assigned the name yet, or any
    /// exception raised by a lazy import resolver.
    pub fn name(key: &'static LocalKey<Self>, name: &str) -> Result<T> {
        Self::load(key)?.ok_or_else(|| raise!(NameError, "name '{name}' is not defined"))
    }

    /// Read the name as an attribute of its module, as `module.name` does.
    ///
    /// # Errors
    ///
    /// Raises `AttributeError` if the module has not assigned the name, or any
    /// exception raised by a lazy import resolver.
    pub fn attribute(key: &'static LocalKey<Self>, module: &str, name: &str) -> Result<T> {
        Self::load(key)?.ok_or_else(|| {
            raise!(
                AttributeError,
                "module '{module}' has no attribute '{name}'"
            )
        })
    }

    /// Read the name for `from module import name`.
    ///
    /// # Errors
    ///
    /// Raises `ImportError` if the module has not assigned the name, or any
    /// exception raised by a lazy import resolver.
    pub fn import(key: &'static LocalKey<Self>, module: &str, name: &str) -> Result<T> {
        Self::load(key)?
            .ok_or_else(|| raise!(ImportError, "cannot import name '{name}' from '{module}'"))
    }
}
