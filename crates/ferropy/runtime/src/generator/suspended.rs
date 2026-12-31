//! Bodies of generators and coroutines, suspended until the code that drives
//! them resumes them.

use std::{
    cell::Cell,
    future,
    pin::{Pin, pin},
    rc::Rc,
    task::{Context, Poll, Waker},
};

use super::{Coroutine, leaked};
use crate::{
    Exception, ExceptionKind, Iterable, Result, Value,
    deferred::{self, Waiting},
    raise,
};

/// What a body belongs to, for the messages of its errors.
#[derive(Clone, Copy)]
pub(super) enum Kind {
    Generator,
    Coroutine,
    AsyncGenerator,
}

impl Kind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Kind::Generator => "generator",
            Kind::Coroutine => "coroutine",
            Kind::AsyncGenerator => "async generator",
        }
    }
}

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
pub(super) struct Channel {
    // The item that the body yields or its return value, and then what the
    // consumer sends back. An exception is an object there, so that this cell
    // is all that a generator needs.
    value: Cell<Option<Value>>,
    // A body that is only asked for the next item tests this alone.
    signal: Cell<Signal>,
    // Whether the body of an asynchronous generator suspends to yield an item
    // and not for an `await`.
    produced: Cell<bool>,
    // Whether the body has ended and drops its variables.
    ending: Cell<bool>,
}

impl Channel {
    pub(super) fn is_ending(&self) -> bool {
        self.ending.get()
    }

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

    // Take the `GeneratorExit` with which the consumer resumes the body, if it
    // sends one.
    #[cold]
    fn exit(&self) -> Option<Exception> {
        if !matches!(self.signal.get(), Signal::Throw | Signal::Close) {
            return None;
        }
        let exception = self.receive().err()?;
        if exception.is(ExceptionKind::GeneratorExit) {
            return Some(exception);
        }
        self.send(Signal::Throw, Some(exception.into()));
        None
    }
}

/// How a consumer resumes a body that has yielded.
pub(crate) enum Resume {
    Next,
    Send(Value),
    Throw(Exception),
}

/// Where a body stops.
pub(crate) enum Stop {
    Yielded(Value),
    Returned(Value),
}

/// The items that the body of a generator hands to its consumer.
pub struct Yields(Rc<Channel>);

/// Marks the end of a generator when it is dropped, before the variables that
/// the body declares earlier.
pub struct Ending<'a>(&'a Channel);

impl Drop for Ending<'_> {
    fn drop(&mut self) {
        self.0.ending.set(true);
    }
}

impl Yields {
    /// Make the generator finished as soon as its body ends, for a body whose
    /// variables can run code that asks for the generator when they are dropped.
    #[must_use]
    pub fn ending(&self) -> Ending<'_> {
        Ending(&self.0)
    }

    /// Mark the item of the suspension that follows as one that the body yields.
    pub(super) fn produces(&self) {
        self.0.produced.set(true);
    }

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
            resume = forwarded(self.sent(item).await, || items.close().map(drop))?;
        }
    }

    /// Await a coroutine that the program holds, and return its result. The
    /// code that drives this body receives what the coroutine suspends with,
    /// and what that code sends and throws reaches the coroutine.
    ///
    /// # Errors
    ///
    /// Raises what the coroutine raises, and `RuntimeError` if it has finished
    /// or something else has started it. Raises `ValueError` if it is running,
    /// and `GeneratorExit` when this body closes, once the coroutine has.
    pub async fn coroutine(&self, coroutine: Coroutine) -> Result<Value> {
        let mut step = coroutine.start()?;
        loop {
            let item = match step {
                Stop::Yielded(item) => item,
                Stop::Returned(value) => return Ok(value),
            };
            let resume = forwarded(self.sent(item).await, || coroutine.close())?;
            step = coroutine.step(resume)?;
        }
    }

    /// Await a value that is a coroutine or an object with an `__await__`, and
    /// return the result.
    ///
    /// # Errors
    ///
    /// Raises what [`Yields::coroutine`] and [`Yields::all`] raise, and
    /// `TypeError` for any other value.
    pub async fn awaitable(&self, value: Value) -> Result<Value> {
        let items = match value {
            Value::Coroutine(coroutine) => return self.coroutine(coroutine).await,
            Value::Future(future) => return self.future(future).await,
            Value::Object(object) => object.waits()?,
            _ => None,
        };
        let items = items.ok_or_else(|| raise!(TypeError, "object can't be awaited"))?;
        self.all(items.into()).await
    }

    /// Run the body of an awaited call in place, where that body can go on
    /// after an exception. Closing a coroutine closes the one that it awaits
    /// and then raises `GeneratorExit` in it, even if the inner one catches
    /// its own.
    ///
    /// # Errors
    ///
    /// Raises what `body` raises, with `RuntimeError` in place of a
    /// `StopIteration`, and when this body closes, `GeneratorExit`,
    /// or `RuntimeError` if `body` suspends again.
    pub async fn awaited<T>(&self, body: impl Future<Output = Result<T>>) -> Result<T> {
        let mut body = pin!(body);
        future::poll_fn(|context| {
            if !self.0.idle()
                && let Some(exit) = self.0.exit()
            {
                return Poll::Ready(Err(self.exited(body.as_mut(), context, exit)));
            }
            body.as_mut().poll(context).map_err(Coroutine::raised)
        })
        .await
    }

    // Close `body` and give the exception to raise in the body that awaits it.
    #[cold]
    fn exited<T>(
        &self,
        mut body: Pin<&mut impl Future<Output = Result<T>>>,
        context: &mut Context,
        exit: Exception,
    ) -> Exception {
        let mut close = || {
            self.0.send(Signal::Close, None);
            let closed = body
                .as_mut()
                .poll(context)
                .map(|result| result.err().map(Coroutine::raised));
            closed.map(|error| error.filter(|error| !error.is(ExceptionKind::GeneratorExit)))
        };
        if let Poll::Ready(error) = close() {
            return error.unwrap_or(exit);
        }
        // Dropping a coroutine that suspended again closes it once more.
        let error = match close() {
            Poll::Ready(error) => error,
            Poll::Pending => Some(ignored(Kind::Coroutine)),
        };
        self.0.value.take();
        if let Some(error) = error {
            unhandled(Kind::Coroutine, &error);
        }
        ignored(Kind::Coroutine)
    }
}

// What a consumer that resumed the outer body with `sent` asks of the generator
// or coroutine to which that body forwards. An exit closes it through `close`.
pub(super) fn forwarded(sent: Result<Value>, close: impl FnOnce() -> Result<()>) -> Result<Resume> {
    match sent {
        Ok(Value::None) => Ok(Resume::Next),
        Ok(value) => Ok(Resume::Send(value)),
        Err(exit) if exit.is(ExceptionKind::GeneratorExit) => {
            close()?;
            Err(exit)
        }
        Err(exception) => Ok(Resume::Throw(exception)),
    }
}

pub(super) fn ignored(kind: Kind) -> Exception {
    raise!(RuntimeError, "{} ignored GeneratorExit", kind.name())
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

/// The code of a generator or a coroutine with the values that it holds.
pub(crate) struct Frame(Pin<Box<dyn Body>>);

/// A body and the state it keeps between items.
pub(super) struct Suspended {
    kind: Kind,
    channel: Rc<Channel>,
    // `None` once the body ends.
    body: Option<Frame>,
    started: bool,
}

impl Suspended {
    pub(super) fn new<F, T>(kind: Kind, body: impl FnOnce(Yields) -> F) -> Self
    where
        F: Future<Output = Result<T>> + 'static,
        T: Output,
    {
        let channel = Rc::<Channel>::default();
        Self {
            kind,
            body: Some(Frame(Box::pin(body(Yields(channel.clone()))))),
            channel,
            started: false,
        }
    }

    /// Resume the body for its next item. Its return value stays in the
    /// channel.
    pub(super) fn next(&mut self) -> Option<Result<Value>> {
        self.started = true;
        let body = self.body.as_mut()?;
        match body.0.as_mut().resume(&self.channel) {
            Poll::Pending => self.channel.value.take().map(Ok),
            Poll::Ready(result) => {
                self.body = None;
                result.err().map(|error| Err(leaked(error, self.kind)))
            }
        }
    }

    pub(super) fn step(&mut self, resume: Resume) -> Result<Stop> {
        match resume {
            Resume::Next | Resume::Send(Value::None) => {}
            Resume::Send(_) if !self.started => {
                return Err(raise!(
                    TypeError,
                    "a {} that has not started takes no value",
                    self.kind.name()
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

    pub(super) fn channel(&self) -> Rc<Channel> {
        self.channel.clone()
    }

    fn returned(&self) -> Value {
        self.channel.value.take().unwrap_or(Value::None)
    }

    /// Report whether the last suspension yielded an item, and forget it.
    pub(super) fn takes_produced(&self) -> bool {
        self.channel.produced.take()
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
            Some(Ok(_)) => Err(ignored(self.kind)),
            None => Ok(self.returned()),
            Some(Err(error)) if error.is(ExceptionKind::GeneratorExit) => Ok(Value::None),
            Some(Err(error)) => Err(error),
        }
    }
}

fn unhandled(kind: Kind, error: &Exception) {
    let article = match kind {
        Kind::AsyncGenerator => "an",
        Kind::Generator | Kind::Coroutine => "a",
    };
    let kind = kind.name();
    crate::eprintln!("Exception ignored while closing {article} {kind}:\n{error}");
}

// CPython closes a generator or coroutine when its last reference goes away,
// where no code can handle an exception.
impl Drop for Suspended {
    fn drop(&mut self) {
        if self.started
            && self.is_open()
            && let Err(error) = deferred::undeferred(|| self.close())
        {
            unhandled(self.kind, &error);
        }
        // The body can hold a generator or a coroutine, and so on to any depth.
        if let Some(body) = self.body.take() {
            deferred::release(Waiting::Frame(body));
        }
    }
}
