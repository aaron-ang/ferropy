//! Futures: results that are not there yet.

use std::{
    cell::{Cell, RefCell},
    fmt,
    hash::{Hash, Hasher},
    mem,
    rc::{Rc, Weak},
};

use super::{
    event_loop::{EventLoop, Turn},
    gathering::Gathering,
    task::Task,
};
use crate::{Class, Description, Exception, ExceptionKind, Result, Value, raise};

pub(super) enum State {
    Pending,
    // With the exception that ended the task, which the first waiter gets.
    Cancelled(Option<Exception>),
    Finished(Value),
    Failed(Exception),
}

/// What a future does beyond holding a result.
pub(super) enum Kind {
    Plain,
    Task(Task),
    Gathering(Gathering),
}

/// What runs once a future is done.
pub(super) enum Watcher {
    // The task that awaits it.
    Task(Future),
    // The `gather` that collects it.
    Gathering(Future),
    // The loop, which ends with it.
    Loop,
}

struct Inner {
    kind: Kind,
    owner: Weak<EventLoop>,
    state: RefCell<State>,
    watchers: RefCell<Vec<Watcher>>,
    // What `cancel` got, for the `CancelledError`.
    message: RefCell<Option<Value>>,
    // Whether the value that a task suspends with comes from an `await` of the
    // future, and not from a `yield` of the program.
    waited: Cell<bool>,
    // Whether something has seen the exception.
    retrieved: Cell<bool>,
}

/// A task, the result of `gather`, or a timer.
#[derive(Clone)]
pub struct Future(Rc<Inner>);

impl Future {
    pub(super) fn new(owner: &EventLoop, kind: Kind) -> Self {
        Self::owned(owner.handle(), kind)
    }

    /// A future of the loop `owner`, which may have ended.
    pub(super) fn owned(owner: Weak<EventLoop>, kind: Kind) -> Self {
        Self(Rc::new(Inner {
            kind,
            owner,
            state: RefCell::new(State::Pending),
            watchers: RefCell::default(),
            message: RefCell::default(),
            waited: Cell::new(false),
            retrieved: Cell::new(false),
        }))
    }

    pub(super) fn plain(owner: &EventLoop) -> Self {
        Self::new(owner, Kind::Plain)
    }

    pub(super) fn task(&self) -> Option<&Task> {
        match &self.0.kind {
            Kind::Task(task) => Some(task),
            Kind::Plain | Kind::Gathering(_) => None,
        }
    }

    pub(super) fn gathering(&self) -> Option<&Gathering> {
        match &self.0.kind {
            Kind::Gathering(gathering) => Some(gathering),
            Kind::Plain | Kind::Task(_) => None,
        }
    }

    /// Report whether the future has a result, an exception or was cancelled.
    #[must_use]
    pub fn is_done(&self) -> bool {
        !matches!(*self.0.state.borrow(), State::Pending)
    }

    /// Report whether the future was cancelled.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        matches!(*self.0.state.borrow(), State::Cancelled(_))
    }

    pub(super) fn kind(&self) -> &Kind {
        &self.0.kind
    }

    /// What tells the future from any other that exists.
    pub(super) fn address(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    /// Record that something has seen the exception.
    pub(super) fn retrieve(&self) {
        self.0.retrieved.set(true);
    }

    pub(super) fn set_message(&self, message: Option<Value>) {
        let replaced = self.0.message.replace(message);
        drop(replaced);
    }

    pub(super) fn message(&self) -> Option<Value> {
        self.0.message.borrow().clone()
    }

    /// The `CancelledError` for whoever waits: the one that ended the task, for
    /// the first of them.
    pub(super) fn cancellation(&self) -> Exception {
        if let State::Cancelled(error) = &mut *self.0.state.borrow_mut()
            && let Some(error) = error.take()
        {
            return error;
        }
        Exception::raised(ExceptionKind::CancelledError, self.message())
    }

    /// The result.
    ///
    /// # Errors
    ///
    /// Raises the exception of a task that failed, `CancelledError` for one
    /// that was cancelled and `InvalidStateError` for one that is not done.
    pub fn result(&self) -> Result<Value> {
        match &*self.0.state.borrow() {
            State::Pending => return Err(raise!(InvalidStateError, "Result is not set.")),
            State::Cancelled(_) => {}
            State::Finished(value) => return Ok(value.clone()),
            State::Failed(error) => {
                self.0.retrieved.set(true);
                return Err(error.clone());
            }
        }
        Err(self.cancellation())
    }

    /// The exception, or `None` if the future has a result.
    ///
    /// # Errors
    ///
    /// Raises `CancelledError` for a future that was cancelled and
    /// `InvalidStateError` for one that is not done.
    pub fn exception(&self) -> Result<Option<Exception>> {
        match &*self.0.state.borrow() {
            State::Pending => return Err(raise!(InvalidStateError, "Exception is not set.")),
            State::Cancelled(_) => {}
            State::Finished(_) => return Ok(None),
            State::Failed(error) => {
                self.0.retrieved.set(true);
                return Ok(Some(error.clone()));
            }
        }
        Err(self.cancellation())
    }

    /// The exception of a future that failed.
    pub(super) fn failure(&self) -> Option<Exception> {
        let State::Failed(error) = &*self.0.state.borrow() else {
            return None;
        };
        self.0.retrieved.set(true);
        Some(error.clone())
    }

    pub(super) fn finish(&self, result: Value) {
        self.settle(State::Finished(result));
    }

    pub(super) fn fail(&self, error: Exception) {
        self.settle(State::Failed(error.shared()));
    }

    /// End a task that let `error`, a `CancelledError`, out.
    pub(super) fn end_cancelled(&self, error: Exception) {
        // CPython keeps the message in the exception alone.
        self.set_message(None);
        self.settle(State::Cancelled(Some(error)));
    }

    /// End a task that returned before `cancel` could raise in it.
    pub(super) fn end_late(&self) {
        self.settle(State::Cancelled(None));
    }

    // Set the state and wake whatever waits, and report whether that worked:
    // nothing can wake once the loop has ended.
    pub(super) fn settle(&self, state: State) -> bool {
        let pending = self.0.state.replace(state);
        debug_assert!(matches!(pending, State::Pending), "a future ends once");
        let watchers = mem::take(&mut *self.0.watchers.borrow_mut());
        let Some(owner) = self.0.owner.upgrade() else {
            return watchers.is_empty();
        };
        for watcher in watchers {
            owner.soon(Turn::Done(self.clone(), watcher));
        }
        true
    }

    /// Run `watcher` once the future is done.
    pub(super) fn watch(&self, watcher: Watcher) {
        self.0.watchers.borrow_mut().push(watcher);
    }

    pub(super) fn owner(&self) -> Weak<EventLoop> {
        self.0.owner.clone()
    }

    pub(super) fn belongs_to(&self, owner: &EventLoop) -> bool {
        self.0.owner.ptr_eq(&owner.handle())
    }

    /// Mark the suspension that follows as an `await` of the future.
    pub(super) fn expect_wait(&self) {
        self.0.waited.set(true);
    }

    pub(super) fn takes_wait(&self) -> bool {
        self.0.waited.take()
    }

    pub(crate) fn class_of(&self) -> Class {
        Class::Program(match self.0.kind {
            Kind::Plain => &FUTURE,
            Kind::Task(_) => &TASK,
            Kind::Gathering(_) => &GATHERING,
        })
    }

    /// The text of the future.
    #[must_use]
    pub fn repr(&self) -> String {
        let state = match *self.0.state.borrow() {
            State::Pending => "pending",
            State::Cancelled(_) => "cancelled",
            State::Finished(_) | State::Failed(_) => "finished",
        };
        format!("<{} {state}>", self.class_of().name())
    }
}

/// The class of futures.
pub static FUTURE: Description = Description {
    name: "Future",
    module: "_asyncio",
    bases: &[],
    construct: None,
    members: None,
    ..Description::PLAIN
};

/// The class of tasks.
pub static TASK: Description = Description {
    name: "Task",
    module: "_asyncio",
    bases: &[&FUTURE],
    construct: None,
    members: None,
    ..Description::PLAIN
};

static GATHERING: Description = Description {
    name: "_GatheringFuture",
    module: "asyncio.tasks",
    bases: &[&FUTURE],
    construct: None,
    members: None,
    ..Description::PLAIN
};

impl fmt::Debug for Future {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

impl PartialEq for Future {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Future {}

impl Hash for Future {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Rc::as_ptr(&self.0).hash(state);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let State::Failed(error) = self.state.get_mut()
            && !self.retrieved.get()
        {
            let kind = match self.kind {
                Kind::Task(_) => "Task",
                Kind::Gathering(_) => "_GatheringFuture",
                Kind::Plain => "Future",
            };
            crate::eprintln!("{kind} exception was never retrieved\n{error}");
        }
    }
}
