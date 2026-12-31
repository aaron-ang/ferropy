//! `gather`: one future for the results of several.

use std::{
    cell::{Cell, OnceCell},
    rc::{Rc, Weak},
};

use super::{
    Watcher,
    event_loop::{EventLoop, Turn, running},
    future::{Future, Kind},
    task,
};
use crate::{Coroutine, Exception, ExceptionKind, PyDict, PyList, Python, Result, Value, raise};

/// The futures that a `gather` collects.
pub(super) struct Gathering {
    // In the order of the arguments, so one can appear twice. Unset if an
    // argument was wrong, so that nothing has the future of the `gather`.
    children: OnceCell<Vec<Future>>,
    // How many distinct ones are not done.
    remaining: Cell<usize>,
    // Whether exceptions are results.
    returns: bool,
    cancelled: Cell<bool>,
}

/// Run `awaitables` at the same time and give the list of their results, as
/// `asyncio.gather` does. `returns` tells whether an exception is a result.
///
/// # Errors
///
/// Raises `RuntimeError` if no loop is running or the loop of a future has
/// ended, `ValueError` for futures of different loops, and `TypeError` for a
/// value that cannot be awaited.
pub fn gather(awaitables: Vec<Value>, returns: bool, python: Python) -> Result<Future> {
    let owner = match (awaitables.first(), running()) {
        (None, active) => {
            let empty = Future::plain(&*active?);
            empty.finish(PyList::new(Vec::new()).into());
            return Ok(empty);
        }
        // The first future decides, unless a loop runs from Python 3.14 on.
        (Some(Value::Future(first)), active) if python < Python::V3_14 || active.is_err() => {
            first.owner()
        }
        (_, active) => active?.handle(),
    };
    let outer = Future::owned(
        owner.clone(),
        Kind::Gathering(Gathering {
            children: OnceCell::new(),
            remaining: Cell::new(0),
            returns,
            cancelled: Cell::new(false),
        }),
    );
    let known = PyDict::new();
    let mut children = Vec::with_capacity(awaitables.len());
    let mut done = Vec::new();
    for awaitable in awaitables {
        // This hashes an object of the program as often as CPython does.
        if known.contains(&awaitable)? {
            children.push(known.get(awaitable)?.future()?);
            continue;
        }
        let child = ensure(&owner, awaitable.clone())?;
        known.set(awaitable, child.clone().into())?;
        children.push(child.clone());
        if let Some(gathering) = outer.gathering() {
            gathering.remaining.update(|remaining| remaining + 1);
        }
        if !child.is_done() {
            child.watch(Watcher::Gathering(outer.clone()));
        } else if python >= Python::V3_12 {
            done.push(child);
        } else {
            open(&owner)?.soon(Turn::Done(child, Watcher::Gathering(outer.clone())));
        }
    }
    if let Some(gathering) = outer.gathering() {
        gathering.children.get_or_init(|| children);
    }
    for child in done {
        collect(&outer, &child);
    }
    Ok(outer)
}

// The loop of `owner`, which must not have ended.
fn open(owner: &Weak<EventLoop>) -> Result<Rc<EventLoop>> {
    let active = owner.upgrade();
    active.ok_or_else(|| raise!(RuntimeError, "Event loop is closed"))
}

// The future of `awaitable`, which is a new task unless it is a future.
fn ensure(owner: &Weak<EventLoop>, awaitable: Value) -> Result<Future> {
    let coroutine = match awaitable {
        Value::Future(future) if future.owner().ptr_eq(owner) => return Ok(future),
        Value::Future(_) => {
            return Err(raise!(ValueError, "the future belongs to a different loop"));
        }
        Value::Coroutine(coroutine) => coroutine,
        Value::Object(_) => Coroutine::new("_wrap_awaitable", |yields| async move {
            yields.awaitable(awaitable).await
        }),
        other => return Err(other.mismatch("an awaitable")),
    };
    match open(owner) {
        Ok(active) => Ok(task::create(&active, coroutine)),
        Err(error) => {
            coroutine.close()?;
            Err(error)
        }
    }
}

impl Gathering {
    pub(super) fn children(&self) -> &[Future] {
        self.children.get().map_or(&[], Vec::as_slice)
    }

    /// Record that a future of the `gather` was cancelled through it.
    pub(super) fn cancel(&self) {
        self.cancelled.set(true);
    }
}

/// Take the result of `child`, which is done, for the `gather` that is `outer`.
pub(super) fn collect(outer: &Future, child: &Future) {
    let Some(gathering) = outer.gathering() else {
        return;
    };
    gathering.remaining.update(|remaining| remaining - 1);
    let failure = child.failure();
    if outer.is_done() || gathering.children.get().is_none() {
        return;
    }
    if !gathering.returns {
        if child.is_cancelled() {
            outer.fail(child.cancellation());
            return;
        }
        if let Some(error) = failure {
            outer.fail(error);
            return;
        }
    }
    if gathering.remaining.get() > 0 {
        return;
    }
    if gathering.cancelled.get() {
        let last = gathering.children().last().unwrap_or(child);
        outer.fail(last.cancellation());
        return;
    }
    let results = gathering.children().iter().map(outcome).collect();
    outer.finish(PyList::new(results).into());
}

// What a `gather` that returns exceptions gives for `child`.
fn outcome(child: &Future) -> Value {
    if child.is_cancelled() {
        let message = child.message().unwrap_or_else(|| Value::Str(String::new()));
        return Exception::raised(ExceptionKind::CancelledError, [message]).into();
    }
    match child.result() {
        Ok(value) => value,
        Err(error) => error.into(),
    }
}
