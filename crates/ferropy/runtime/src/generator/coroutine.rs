//! Coroutines that the program holds as values. An `await` of a call runs the
//! callee's body in place instead and creates none.

use std::{
    cell::{RefCell, RefMut},
    fmt,
    hash::{Hash, Hasher},
    rc::Rc,
};

use super::{
    leaked,
    suspended::{Kind, Resume, Stop, Suspended, Yields},
};
use crate::{Exception, Result, Value, raise};

struct Inner {
    name: &'static str,
    // `None` once the coroutine finishes, and borrowed while it runs.
    body: RefCell<Option<Suspended>>,
}

/// A call of an `async def` that the program assigns, passes, returns or
/// stores. Every handle drives the same body, which runs once.
#[derive(Clone)]
pub struct Coroutine(Rc<Inner>);

impl Coroutine {
    /// A coroutine that runs `body` once something drives it. `name` is the
    /// qualified name of its function.
    pub fn new<F>(name: &'static str, body: impl FnOnce(Yields) -> F) -> Self
    where
        F: Future<Output = Result<Value>> + 'static,
    {
        let body = Suspended::new(Kind::Coroutine, body);
        Self(Rc::new(Inner {
            name,
            body: RefCell::new(Some(body)),
        }))
    }

    /// Run the coroutine until it suspends again, which gives `value` to the
    /// `yield` where it stopped, and return what it suspends with.
    ///
    /// # Errors
    ///
    /// Raises `StopIteration` with the coroutine's result when it returns, and
    /// what it raises. Raises `TypeError` if `value` is not `None` and the
    /// coroutine has not started, `RuntimeError` if it has finished and
    /// `ValueError` if it is running.
    pub fn send(&self, value: Value) -> Result<Value> {
        // As in CPython, the call holds the value until the coroutine stops.
        let _held = value.clone();
        super::item(self.step(Resume::Send(value))?)
    }

    /// Raise `exception` where the coroutine stopped, and run it until it
    /// suspends again.
    ///
    /// # Errors
    ///
    /// Raises what [`Coroutine::send`] raises, and `exception` if the coroutine
    /// does not handle it or has not started.
    pub fn throw(&self, exception: Exception) -> Result<Value> {
        super::item(self.step(Resume::Throw(exception))?)
    }

    /// [`Coroutine::throw`] as it was before Python 3.12, where a
    /// `StopIteration` that ends a coroutine before it starts becomes a
    /// `RuntimeError` too.
    ///
    /// # Errors
    ///
    /// Raises what [`Coroutine::throw`] raises, with that replacement.
    pub fn throw_replacing_stop(&self, exception: Exception) -> Result<Value> {
        let unstarted = self
            .state()?
            .as_ref()
            .is_some_and(|body| !body.is_started());
        self.throw(if unstarted {
            Self::raised(exception)
        } else {
            exception
        })
    }

    /// Finish the coroutine, running the `finally` clauses around the place
    /// where it stopped.
    ///
    /// # Errors
    ///
    /// Raises what those clauses raise, `RuntimeError` if the coroutine
    /// suspends again, and `ValueError` if it is running.
    pub fn close(&self) -> Result<()> {
        let mut state = self.state()?;
        let Some(body) = &mut *state else {
            return Ok(());
        };
        let result = body.close();
        if !body.is_started() || !body.is_open() {
            finish(state);
        }
        result.map(drop)
    }

    // Start the coroutine for an `await`, which must be the only one.
    pub(super) fn start(&self) -> Result<Stop> {
        if self.state()?.as_ref().is_some_and(Suspended::is_started) {
            return Err(raise!(RuntimeError, "coroutine is being awaited already"));
        }
        self.step(Resume::Next)
    }

    // Resume the coroutine, or start it.
    pub(crate) fn step(&self, resume: Resume) -> Result<Stop> {
        let mut state = self.state()?;
        let Some(body) = &mut *state else {
            return Err(raise!(
                RuntimeError,
                "cannot reuse already awaited coroutine"
            ));
        };
        let step = match resume {
            Resume::Throw(exception) if !body.is_started() => Err(exception),
            resume => {
                let step = body.step(resume);
                if body.is_open() {
                    return step;
                }
                step
            }
        };
        finish(state);
        step
    }

    /// What an awaited body that raises `error` raises in the body that awaits
    /// it: `RuntimeError` in place of a `StopIteration`.
    #[cold]
    #[must_use]
    pub fn raised(error: Exception) -> Exception {
        leaked(error, Kind::Coroutine)
    }

    /// The text of the coroutine.
    #[must_use]
    pub fn repr(&self) -> String {
        format!("<coroutine object {}>", self.0.name)
    }

    fn state(&self) -> Result<RefMut<'_, Option<Suspended>>> {
        let state = self.0.body.try_borrow_mut();
        state.map_err(|_| raise!(ValueError, "coroutine already executing"))
    }
}

impl fmt::Debug for Coroutine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

impl PartialEq for Coroutine {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Coroutine {}

impl Hash for Coroutine {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Rc::as_ptr(&self.0).hash(state);
    }
}

// Dropping what the body holds can run code that asks for the coroutine, so the
// borrow of its state ends first.
fn finish(mut state: RefMut<Option<Suspended>>) {
    let finished = state.take();
    drop(state);
    drop(finished);
}

impl Drop for Inner {
    fn drop(&mut self) {
        let body = self.body.get_mut();
        if body.as_ref().is_some_and(|body| !body.is_started()) {
            let name = self.name;
            crate::eprintln!("RuntimeWarning: coroutine '{name}' was never awaited");
        }
    }
}

#[cfg(test)]
mod tests;
