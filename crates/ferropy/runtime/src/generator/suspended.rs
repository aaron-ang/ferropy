//! Bodies of generators, suspended between two items.

use std::{
    cell::Cell,
    future,
    pin::Pin,
    rc::Rc,
    task::{Context, Poll, Waker},
};

use crate::{Exception, ExceptionKind, Iterable, Result, Value, raise};

/// How the consumer resumed the body.
#[derive(Clone, Copy, Default)]
enum Signal {
    #[default]
    Next,
    // The value to give or the exception to raise is in the channel.
    Send,
    Throw,
    Close,
}

/// What a suspended body and the code that resumes it hand to each other.
#[derive(Default)]
struct Channel {
    // The item that the body yields or its return value, and then what the
    // consumer sends back. An exception is an object there, so that this cell
    // is all that a generator needs.
    value: Cell<Option<Value>>,
    // A body that is only asked for the next item tests this alone.
    signal: Cell<Signal>,
}

impl Channel {
    fn send(&self, signal: Signal, value: Option<Value>) {
        self.value.set(value);
        self.signal.set(signal);
    }

    // Whether the consumer only asks for the next item.
    #[inline]
    fn idle(&self) -> bool {
        matches!(self.signal.get(), Signal::Next)
    }

    // Take what the consumer sends or throws.
    #[cold]
    fn receive(&self) -> Result<Value> {
        let value = self.value.take().unwrap_or_default();
        match self.signal.take() {
            Signal::Next | Signal::Send => Ok(value),
            Signal::Throw => Err(value.exception().unwrap_or_else(|error| error)),
            Signal::Close => Err(Exception::new(ExceptionKind::GeneratorExit, "")),
        }
    }
}

/// How a consumer resumes a body that has yielded.
pub(super) enum Resume {
    Next,
    Send(Value),
    Throw(Exception),
}

/// Where a body stops.
pub(super) enum Stop {
    Yielded(Value),
    Returned(Value),
}

/// The items that the body of a generator hands to its consumer.
pub struct Yields(Rc<Channel>);

impl Yields {
    /// Suspend the body until the consumer resumes it, and drop the value that
    /// the consumer sends.
    ///
    /// # Errors
    ///
    /// Raises the exception that the consumer throws, which is
    /// `GeneratorExit` when the generator closes.
    #[inline]
    pub fn item(&self, item: Value) -> impl Future<Output = Result<()>> {
        self.0.value.set(Some(item));
        let mut suspended = false;
        future::poll_fn(move |_| {
            if !suspended {
                suspended = true;
                return Poll::Pending;
            }
            Poll::Ready(if self.0.idle() {
                Ok(())
            } else {
                self.0.receive().map(drop)
            })
        })
    }

    /// Suspend the body until the consumer resumes it, and return the value
    /// that the consumer sends: `None` when it asks for the next item.
    ///
    /// # Errors
    ///
    /// Raises what [`Yields::item`] raises.
    #[inline]
    pub fn sent(&self, item: Value) -> impl Future<Output = Result<Value>> {
        self.0.value.set(Some(item));
        let mut suspended = false;
        future::poll_fn(move |_| {
            if !suspended {
                suspended = true;
                return Poll::Pending;
            }
            Poll::Ready(if self.0.idle() {
                Ok(Value::None)
            } else {
                self.0.receive()
            })
        })
    }

    /// Yield every item of `iterable`, as `yield from` does, and return what
    /// a generator that it holds returns. That generator receives what the
    /// consumer sends and throws.
    ///
    /// # Errors
    ///
    /// Raises what iterating raises, and what the consumer throws into an
    /// iterator that is no generator. Raises `GeneratorExit` when the
    /// generator closes, once a generator that `iterable` holds has closed.
    pub async fn all(&self, iterable: Iterable) -> Result<Value> {
        let items = iterable.start()?;
        let mut resume = Resume::Next;
        loop {
            let thrown = matches!(resume, Resume::Throw(_));
            let item = match items.step(resume) {
                Ok(Stop::Yielded(item)) => item,
                Ok(Stop::Returned(value)) => return Ok(value),
                // A `StopIteration` of the iterator ends it. One that the
                // consumer throws does so only in a finished generator, since
                // other iterators do not receive it.
                Err(stop)
                    if stop.is(ExceptionKind::StopIteration)
                        && (!thrown || items.is_finished()) =>
                {
                    return Ok(stop.shared().raisable()?.kept());
                }
                Err(error) => return Err(error),
            };
            resume = match self.sent(item).await {
                Ok(Value::None) => Resume::Next,
                Ok(value) => Resume::Send(value),
                Err(exit) if exit.is(ExceptionKind::GeneratorExit) => {
                    items.close()?;
                    return Err(exit);
                }
                Err(exception) => Resume::Throw(exception),
            };
        }
    }
}

/// What the code of a generator returns: a value, or `()` for none.
pub(super) trait Output {
    fn value(self) -> Option<Value>;
}

impl Output for () {
    fn value(self) -> Option<Value> {
        None
    }
}

impl Output for Value {
    fn value(self) -> Option<Value> {
        Some(self)
    }
}

// The code of a generator. Each future keeps the type of its own result, so one
// that returns nothing holds no value.
trait Body {
    fn resume(self: Pin<&mut Self>, channel: &Channel) -> Poll<Result<()>>;
}

impl<F: Future<Output = Result<T>>, T: Output> Body for F {
    #[inline]
    fn resume(self: Pin<&mut Self>, channel: &Channel) -> Poll<Result<()>> {
        self.poll(&mut Context::from_waker(Waker::noop()))
            .map_ok(|output| {
                if let Some(value) = output.value() {
                    channel.value.set(Some(value));
                }
            })
    }
}

/// A generator's body and the state it keeps between items.
pub(super) struct Suspended {
    channel: Rc<Channel>,
    // `None` once the body ends.
    body: Option<Pin<Box<dyn Body>>>,
    started: bool,
}

impl Suspended {
    pub(super) fn new<F, T>(body: impl FnOnce(Yields) -> F) -> Self
    where
        F: Future<Output = Result<T>> + 'static,
        T: Output,
    {
        let channel = Rc::<Channel>::default();
        Self {
            body: Some(Box::pin(body(Yields(channel.clone())))),
            channel,
            started: false,
        }
    }

    /// Resume the body for its next item. Its return value stays in the
    /// channel.
    pub(super) fn next(&mut self) -> Option<Result<Value>> {
        self.started = true;
        let body = self.body.as_mut()?;
        match body.as_mut().resume(&self.channel) {
            Poll::Pending => self.channel.value.take().map(Ok),
            Poll::Ready(result) => {
                self.body = None;
                result.err().map(|error| Err(super::leaked(error)))
            }
        }
    }

    pub(super) fn step(&mut self, resume: Resume) -> Result<Stop> {
        match resume {
            Resume::Next | Resume::Send(Value::None) => {}
            Resume::Send(_) if !self.started => {
                return Err(raise!(
                    TypeError,
                    "a generator that has not started takes no value"
                ));
            }
            Resume::Send(value) => self.channel.send(Signal::Send, Some(value)),
            Resume::Throw(exception) => self.channel.send(Signal::Throw, Some(exception.into())),
        }
        match self.next() {
            Some(item) => item.map(Stop::Yielded),
            None => Ok(Stop::Returned(self.returned())),
        }
    }

    fn returned(&self) -> Value {
        self.channel.value.take().unwrap_or(Value::None)
    }

    /// Report whether the body has run.
    pub(super) fn is_started(&self) -> bool {
        self.started
    }

    /// Report whether the body can still yield.
    pub(super) fn is_open(&self) -> bool {
        self.body.is_some()
    }

    /// Raise `GeneratorExit` where the body stopped, which ends it unless it
    /// yields again, and give what it returns.
    pub(super) fn close(&mut self) -> Result<Value> {
        if !self.started || self.body.is_none() {
            return Ok(Value::None);
        }
        self.channel.send(Signal::Close, None);
        match self.next() {
            Some(Ok(_)) => Err(raise!(RuntimeError, "generator ignored GeneratorExit")),
            None => Ok(self.returned()),
            Some(Err(error)) if error.is(ExceptionKind::GeneratorExit) => Ok(Value::None),
            Some(Err(error)) => Err(error),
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
