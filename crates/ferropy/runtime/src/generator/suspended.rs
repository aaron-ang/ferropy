//! Bodies of generators, suspended between two items.

use std::{
    cell::Cell,
    future,
    pin::Pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

use crate::{Exception, ExceptionKind, Iterable, Result, Value, raise};

#[derive(Default)]
struct Slot {
    item: Cell<Option<Value>>,
    closing: Cell<bool>,
}

impl Slot {
    #[cold]
    fn exit(&self) -> Exception {
        self.closing.set(false);
        Exception::new(ExceptionKind::GeneratorExit, "")
    }
}

/// The items that the body of a generator hands to its consumer.
pub struct Yields(Rc<Slot>);

impl Yields {
    /// Suspend the body until the consumer asks for the item after `item`.
    ///
    /// # Errors
    ///
    /// Raises `GeneratorExit` when the generator closes instead.
    #[inline]
    pub fn item(&self, item: Value) -> impl Future<Output = Result<()>> {
        self.0.item.set(Some(item));
        let mut resumed = false;
        future::poll_fn(move |_| {
            if !resumed {
                resumed = true;
                return Poll::Pending;
            }
            Poll::Ready(if self.0.closing.get() {
                Err(self.0.exit())
            } else {
                Ok(())
            })
        })
    }

    /// Yield every item of `iterable`, as `yield from` does.
    ///
    /// # Errors
    ///
    /// Raises what iterating raises. Raises `GeneratorExit` when the
    /// generator closes, once a generator that `iterable` holds has closed.
    pub async fn all(&self, iterable: Iterable) -> Result<()> {
        let mut items = iterable.iter();
        while let Some(item) = items.next() {
            if let Err(exit) = self.item(item?).await {
                items.close()?;
                return Err(exit);
            }
        }
        Ok(())
    }
}

/// A generator's body and the state it keeps between items.
pub(super) struct Suspended {
    slot: Rc<Slot>,
    // `None` once the body ends.
    body: Option<Pin<Box<dyn Future<Output = Result<()>>>>>,
    started: bool,
}

impl Suspended {
    pub(super) fn new<F>(body: impl FnOnce(Yields) -> F) -> Self
    where
        F: Future<Output = Result<()>> + 'static,
    {
        let slot = Rc::<Slot>::default();
        Self {
            body: Some(Box::pin(body(Yields(slot.clone())))),
            slot,
            started: false,
        }
    }

    pub(super) fn next(&mut self) -> Option<Result<Value>> {
        self.started = true;
        let body = self.body.as_mut()?;
        match body.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Pending => self.slot.item.take().map(Ok),
            Poll::Ready(result) => {
                self.body = None;
                result.err().map(|error| Err(super::leaked(error)))
            }
        }
    }

    /// Report whether the body can still yield.
    pub(super) fn is_open(&self) -> bool {
        self.body.is_some()
    }

    /// Raise `GeneratorExit` where the body stopped, which ends it unless it
    /// yields again.
    pub(super) fn close(&mut self) -> Result<()> {
        if !self.started || self.body.is_none() {
            self.body = None;
            return Ok(());
        }
        self.slot.closing.set(true);
        match self.next() {
            Some(Ok(_)) => Err(raise!(RuntimeError, "generator ignored GeneratorExit")),
            Some(Err(error)) if !error.is(ExceptionKind::GeneratorExit) => Err(error),
            _ => Ok(()),
        }
    }
}

// CPython closes a generator when its last reference goes away, where no code
// can handle an exception.
impl Drop for Suspended {
    fn drop(&mut self) {
        if let Err(error) = self.close() {
            crate::eprintln!("Exception ignored while closing a generator:\n{error}");
        }
    }
}
