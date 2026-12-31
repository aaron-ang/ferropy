//! The part of `asyncio` that native programs have: an event loop for one
//! thread, tasks, `gather` and `sleep`. The loop has a queue of what is ready
//! to run and a heap of timers, and it exists only while [`run`] runs.
//!
//! The order in which it runs callbacks follows `CPython`'s: what becomes ready
//! waits until everything that was ready before it has run.

use std::rc::Rc;

mod cancellation;
mod event_loop;
mod future;
mod gathering;
mod task;

use self::{
    event_loop::{EventLoop, Pause, running},
    future::Watcher,
};
pub use self::{
    future::{FUTURE, Future, TASK},
    gathering::gather,
};
use crate::{
    Coroutine, Exception, ExceptionKind, PyInt, PyNumber, PyTuple, Python, Result, Value, Yields,
    raise,
};

// The release does not matter to a `gather` of awaitables that are not done.
const NEWEST: Python = Python::V3_14;

/// Run `main` and the tasks that it creates until it ends, as `asyncio.run`
/// does, then cancel the tasks that are left and close the asynchronous
/// generators.
///
/// # Errors
///
/// Raises what `main` raises, `RuntimeError` if a loop is running already,
/// `RecursionError` if a task that is left waits for itself through others, and
/// the `SystemExit` of any task.
pub fn run(main: Coroutine) -> Result<Value> {
    let active = event_loop::enter()?;
    let main = task::create(&active, main);
    let result = active.complete(&main);
    close(&active)?;
    result
}

// Finish what the main task left.
fn close(active: &EventLoop) -> Result<()> {
    let tasks = active.pending();
    if !tasks.is_empty() {
        for task in &tasks {
            task.cancel(None)?;
        }
        let all = tasks.iter().cloned().map(Value::from).collect();
        active.complete(&gather(all, true, NEWEST)?)?;
        for task in tasks {
            if let Some(error) = task.failure() {
                unhandled("unhandled exception during asyncio.run() shutdown", &error);
            }
        }
    }
    let generators = Coroutine::new("shutdown_asyncgens", close_generators);
    active.complete(&task::create(active, generators))?;
    // CPython takes one more turn, for the threads that natives do not have.
    let threads = Coroutine::new("shutdown_default_executor", |_| async { Ok(Value::None) });
    active.complete(&task::create(active, threads))?;
    Ok(())
}

async fn close_generators(yields: Yields) -> Result<Value> {
    let active = running()?;
    let generators = active.generators();
    if generators.is_empty() {
        return Ok(Value::None);
    }
    let closing = generators.into_iter().map(event_loop::closing);
    let closing = closing.map(Value::Coroutine).collect();
    let closed = yields.future(gather(closing, true, NEWEST)?);
    for result in closed.await?.list()?.snapshot() {
        if let Ok(error) = result.exception()
            && error.is(ExceptionKind::Exception)
        {
            unhandled(
                "an error occurred during closing of asynchronous generator",
                &error,
            );
        }
    }
    Ok(Value::None)
}

fn unhandled(event: &str, error: &Exception) {
    crate::eprintln!("{event}\n{error}");
}

/// Start a task that runs `coroutine`, as `asyncio.create_task` does. It runs
/// once the code that is running suspends.
///
/// # Errors
///
/// Raises `RuntimeError` if no loop is running.
pub fn create_task(coroutine: Coroutine) -> Result<Future> {
    Ok(task::create(&*running()?, coroutine))
}

/// The coroutine of `asyncio.sleep`, for a program that does not await the call
/// at once.
#[must_use]
pub fn sleep(delay: Value, result: Value, python: Python) -> Coroutine {
    Coroutine::new("sleep", |yields| async move {
        yields.sleep(delay, result, python).await
    })
}

/// The list that [`gather`] gives, as the tuple that its type promises.
///
/// # Errors
///
/// Raises a type error for any other value.
pub fn unpacked(results: Value) -> Result<PyTuple> {
    Ok(PyTuple::new(results.list()?.snapshot()))
}

impl Yields {
    /// Wait for `delay` seconds and return `result`, as `asyncio.sleep` does.
    ///
    /// # Errors
    ///
    /// Raises what the code that drives this body throws, `ValueError` for a
    /// NaN from Python 3.13 on, and `RuntimeError` if no loop is running.
    pub async fn sleep(&self, delay: Value, result: Value, python: Python) -> Result<Value> {
        let mut delay = match delay.real()? {
            // This can be out of the range of a float.
            PyNumber::Int(delay) if delay < PyInt::from(0) => 0.0,
            delay => delay.float()?,
        };
        if delay <= 0.0 {
            self.sent(Value::None).await?;
            return Ok(result);
        }
        if delay.is_nan() {
            // Earlier releases do not wait for it.
            delay = 0.0;
            if python >= Python::V3_13 {
                return Err(raise!(ValueError, "Invalid delay: NaN (not a number)"));
            }
        }
        let active = running()?;
        let pause = Rc::new(Pause {
            future: Future::plain(&active),
            result,
        });
        active.after(delay, &pause);
        drop(active);
        // The timer lasts until this drops, even if the program holds the future.
        self.future(pause.future.clone()).await
    }

    /// Await a future or a task, and return its result.
    ///
    /// # Errors
    ///
    /// Raises what the task raises, `CancelledError` if it was cancelled, and
    /// what the code that drives this body throws.
    pub async fn future(&self, future: Future) -> Result<Value> {
        if !future.is_done() {
            future.expect_wait();
            self.sent(Value::Future(future.clone())).await?;
            if !future.is_done() {
                return Err(raise!(RuntimeError, "await wasn't used with future"));
            }
        }
        future.result()
    }
}

#[cfg(test)]
mod tests;
