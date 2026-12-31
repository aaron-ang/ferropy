//! `cancel`, which reaches through tasks and `gather`s to what they wait for.

use std::collections::HashSet;

use super::future::{Future, Kind, State};
use crate::{Result, Value, raise};

// A task or a `gather` whose own futures are being cancelled.
struct Visit {
    future: Future,
    // How many of its futures were cancelled or are being cancelled.
    seen: usize,
    // Whether cancelling one of them had an effect.
    any: bool,
}

impl Visit {
    fn new(future: Future) -> Self {
        Self {
            future,
            seen: 0,
            any: false,
        }
    }

    fn next(&mut self) -> Option<Future> {
        let next = match self.future.kind() {
            Kind::Task(task) if self.seen == 0 => task.awaited(),
            Kind::Plain | Kind::Task(_) => None,
            Kind::Gathering(gathering) => gathering.children().get(self.seen).cloned(),
        };
        self.seen += 1;
        next
    }

    // Record the cancellation, and report whether it can have an effect.
    fn end(self, message: Option<&Value>) -> bool {
        match self.future.kind() {
            Kind::Task(task) if !self.any => {
                task.cancel_next();
                self.future.set_message(message.cloned());
            }
            Kind::Gathering(gathering) if self.any => gathering.cancel(),
            Kind::Gathering(_) => return false,
            Kind::Plain | Kind::Task(_) => {}
        }
        true
    }
}

impl Future {
    /// Cancel the future, and report whether that can still have an effect. A
    /// task gets `CancelledError` where it stopped, which it can handle.
    ///
    /// # Errors
    ///
    /// Raises `RecursionError` for a task that waits for itself through others,
    /// and `RuntimeError` if something waits but the loop has ended.
    pub fn cancel(&self, message: Option<&Value>) -> Result<bool> {
        if let Some(cancelled) = self.cancel_alone(message)? {
            return Ok(cancelled);
        }
        // A program can chain more tasks than calls fit on the stack.
        let mut path = vec![Visit::new(self.clone())];
        let mut entered = HashSet::from([self.address()]);
        while let Some(mut visit) = path.pop() {
            let Some(next) = visit.next() else {
                entered.remove(&visit.future.address());
                let cancelled = visit.end(message);
                let Some(waiting) = path.last_mut() else {
                    return Ok(cancelled);
                };
                waiting.any |= cancelled;
                continue;
            };
            if let Some(cancelled) = next.cancel_alone(message)? {
                visit.any |= cancelled;
                path.push(visit);
                continue;
            }
            path.push(visit);
            if !entered.insert(next.address()) {
                return Err(raise!(RecursionError, "maximum recursion depth exceeded"));
            }
            path.push(Visit::new(next));
        }
        Ok(false)
    }

    // Cancel a future that waits for no other, and report whether that had an
    // effect. Gives `None` for any other future.
    fn cancel_alone(&self, message: Option<&Value>) -> Result<Option<bool>> {
        if self.is_done() {
            // As in CPython, whoever cancels a failed task has seen its exception.
            if self.gathering().is_none() {
                self.retrieve();
            }
            return Ok(Some(false));
        }
        if !matches!(self.kind(), Kind::Plain) {
            return Ok(None);
        }
        self.set_message(message.cloned());
        if !self.settle(State::Cancelled(None)) {
            return Err(raise!(RuntimeError, "Event loop is closed"));
        }
        Ok(Some(true))
    }
}
