//! Tasks: futures that the loop runs a coroutine for.

use std::cell::{Cell, RefCell};

use super::{
    Watcher,
    event_loop::{EventLoop, Turn},
    future::{Future, Kind},
    unhandled,
};
use crate::{
    Coroutine, Exception, ExceptionKind, Result, Value,
    generator::{Resume, Stop},
    raise,
};

/// The state of a task beside that of its future.
pub(super) struct Task {
    number: u64,
    // `None` once the task ends.
    coroutine: RefCell<Option<Coroutine>>,
    // What the coroutine awaits.
    awaited: RefCell<Option<Future>>,
    // Whether the next step raises `CancelledError` in the coroutine.
    cancelling: Cell<bool>,
}

/// Start a task in `active` that runs `coroutine`.
pub(super) fn create(active: &EventLoop, coroutine: Coroutine) -> Future {
    let number = active.number();
    let task = Future::new(
        active,
        Kind::Task(Task {
            number,
            coroutine: RefCell::new(Some(coroutine)),
            awaited: RefCell::default(),
            cancelling: Cell::new(false),
        }),
    );
    active.add(number, &task);
    active.soon(Turn::Step(task.clone(), None));
    task
}

impl Task {
    pub(super) fn awaited(&self) -> Option<Future> {
        self.awaited.borrow().clone()
    }

    /// Raise `CancelledError` in the coroutine at the next step.
    pub(super) fn cancel_next(&self) {
        self.cancelling.set(true);
    }
}

/// Resume the coroutine of `future`, raising `thrown` in it if there is one,
/// until it suspends or ends.
///
/// # Errors
///
/// Raises the `SystemExit` with which the coroutine ends the program.
pub(super) fn step(active: &EventLoop, future: &Future, thrown: Option<Exception>) -> Result<()> {
    let Some(task) = future.task() else {
        return Ok(());
    };
    let Some(coroutine) = task.coroutine.borrow().clone() else {
        return Ok(());
    };
    let thrown = if task.cancelling.take() {
        let cancels = |error: &Exception| error.is(ExceptionKind::CancelledError);
        thrown
            .filter(cancels)
            .or_else(|| Some(future.cancellation()))
    } else {
        thrown
    };
    let awaited = task.awaited.take();
    drop(awaited);
    let resume = thrown.map_or(Resume::Next, Resume::Throw);
    let result = match coroutine.step(resume) {
        Ok(Stop::Yielded(value)) => {
            suspend(active, future, task, value);
            return Ok(());
        }
        Ok(Stop::Returned(value)) => Ok(value),
        Err(error) => Err(error.shared()),
    };
    active.remove(task.number);
    let finished = task.coroutine.take();
    drop((coroutine, finished));
    match result {
        // The task was cancelled as it ran its last step.
        Ok(_) if task.cancelling.take() => future.end_late(),
        Ok(value) => future.finish(value),
        Err(error) if error.is(ExceptionKind::CancelledError) => {
            future.end_cancelled(error);
        }
        Err(error) if error.is(ExceptionKind::SystemExit) => {
            future.fail(error.clone());
            // The program ends with it.
            future.failure();
            return Err(error);
        }
        Err(error) => future.fail(error),
    }
    Ok(())
}

// Wait for what the coroutine suspended with.
fn suspend(active: &EventLoop, future: &Future, task: &Task, value: Value) {
    let error = match value {
        Value::None => {
            active.soon(Turn::Step(future.clone(), None));
            return;
        }
        Value::Future(awaited) if !awaited.belongs_to(active) => {
            raise!(
                RuntimeError,
                "a task got a future attached to a different loop"
            )
        }
        Value::Future(awaited) if !awaited.takes_wait() => {
            raise!(RuntimeError, "`yield` of a future in place of `yield from`")
        }
        Value::Future(awaited) if awaited == *future => {
            raise!(RuntimeError, "a task cannot await on itself")
        }
        Value::Future(awaited) => {
            awaited.watch(Watcher::Task(future.clone()));
            task.awaited.replace(Some(awaited.clone()));
            if task.cancelling.get() {
                match awaited.cancel(future.message().as_ref()) {
                    Ok(cancelled) => task.cancelling.set(!cancelled),
                    Err(error) => unhandled("exception in a step of a task", &error),
                }
            }
            return;
        }
        _ => raise!(RuntimeError, "a task got a value that is no future"),
    };
    active.soon(Turn::Step(future.clone(), Some(error)));
}
