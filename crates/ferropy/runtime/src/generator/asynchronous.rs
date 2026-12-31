//! Asynchronous generators, whose bodies can both `await` and `yield`.

use std::{
    cell::{Cell, RefCell},
    fmt,
    hash::{Hash, Hasher},
    rc::{Rc, Weak},
};

use super::{
    leaked,
    suspended::{Kind, Resume, Stop, Suspended, Yields, forwarded, ignored},
};
use crate::{Exception, ExceptionKind, Result, Value, raise};

struct Inner {
    name: &'static str,
    // `None` once the generator finishes, and borrowed while it runs.
    body: RefCell<Option<Suspended>>,
    // Whether an operation on the generator has begun and not ended, which an
    // `await` in the body can suspend.
    running: Cell<bool>,
    // Whether `aclose` has begun, after which only `__anext__` and `asend`
    // resume a body that ignored it.
    closed: Cell<bool>,
    // Whether it started in an event loop, which then closes it.
    looped: Cell<bool>,
}

/// What an event loop does with the asynchronous generators of its thread, as
/// the hooks that `sys.set_asyncgen_hooks` sets.
#[derive(Clone, Copy)]
pub(crate) struct Hooks {
    /// Runs when a generator starts.
    pub(crate) started: fn(&AsyncGenerator),
    /// Closes a generator that the program dropped before its end.
    pub(crate) dropped: fn(AsyncGenerator),
}

thread_local! {
    static HOOKS: Cell<Option<Hooks>> = const { Cell::new(None) };
}

impl Hooks {
    pub(crate) fn install(hooks: Option<Self>) {
        HOOKS.set(hooks);
    }
}

/// A generator that the program may have dropped.
pub(crate) struct WeakGenerator(Weak<Inner>);

impl WeakGenerator {
    pub(crate) fn upgrade(&self) -> Option<AsyncGenerator> {
        self.0.upgrade().map(AsyncGenerator)
    }
}

/// A call of an `async def` that yields. Every handle advances the same body.
#[derive(Clone)]
pub struct AsyncGenerator(Rc<Inner>);

// Where the body stops.
enum Step {
    Yielded(Value),
    // What an `await` in the body suspends with, for the code that drives the
    // whole chain of awaits.
    Awaiting(Value),
    Returned,
}

impl AsyncGenerator {
    /// An asynchronous generator that runs `body` once something asks for its
    /// first item. `name` is the qualified name of its function.
    pub fn new<F>(name: &'static str, body: impl FnOnce(Yields) -> F) -> Self
    where
        F: Future<Output = Result<()>> + 'static,
    {
        let body = Suspended::new(Kind::AsyncGenerator, body);
        Self(Rc::new(Inner {
            name,
            body: RefCell::new(Some(body)),
            running: Cell::new(false),
            closed: Cell::new(false),
            looped: Cell::new(false),
        }))
    }

    /// The text of the asynchronous generator.
    #[must_use]
    pub fn repr(&self) -> String {
        format!("<async_generator object {}>", self.0.name)
    }

    pub(crate) fn downgrade(&self) -> WeakGenerator {
        WeakGenerator(Rc::downgrade(&self.0))
    }

    // Begin an operation, which must be the only one.
    fn begin(&self) -> Result<()> {
        if self.0.running.replace(true) {
            return Err(raise!(RuntimeError, "async generator is already running"));
        }
        if let Some(hooks) = HOOKS.get()
            && self.is_unstarted()
        {
            self.0.looped.set(true);
            (hooks.started)(self);
        }
        Ok(())
    }

    fn is_finished(&self) -> bool {
        // The body is borrowed only while it runs.
        self.0.body.try_borrow().is_ok_and(|body| body.is_none())
    }

    fn is_unstarted(&self) -> bool {
        let body = self.0.body.try_borrow();
        body.is_ok_and(|body| body.as_ref().is_some_and(|body| !body.is_started()))
    }

    // Finish a generator whose body has ended or never runs. Dropping what the
    // body holds can run code that asks for the generator, so the borrow of its
    // state ends first.
    fn finish(&self) {
        let finished = self.0.body.take();
        self.0.running.set(false);
        drop(finished);
    }

    // Resume the body, which ends the operation unless an `await` suspends it.
    fn step(&self, resume: Resume) -> Result<Step> {
        let mut state = self.0.body.borrow_mut();
        let Some(body) = &mut *state else {
            drop(state);
            self.0.running.set(false);
            return Ok(Step::Returned);
        };
        let stop = body.step(resume);
        let produced = body.takes_produced();
        let open = body.is_open();
        drop(state);
        if !open {
            self.finish();
        }
        Ok(match stop {
            Ok(Stop::Yielded(item)) if !produced => return Ok(Step::Awaiting(item)),
            Ok(Stop::Yielded(item)) => {
                self.0.running.set(false);
                Step::Yielded(item)
            }
            Ok(Stop::Returned(_)) => Step::Returned,
            Err(error) => {
                self.0.running.set(false);
                return Err(error);
            }
        })
    }

    // Raise `GeneratorExit` in the body, whose operation the code that awaits
    // it abandons.
    fn interrupt(&self, closing: bool) -> Result<()> {
        let exit = Exception::new(ExceptionKind::GeneratorExit, "");
        match self.step(Resume::Throw(exit)) {
            Ok(Step::Awaiting(_)) => Err(ignored(Kind::Coroutine)),
            Ok(Step::Yielded(_)) if closing => Err(ignored(Kind::AsyncGenerator)),
            Ok(_) => Ok(()),
            Err(error) if ends(&error) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

// An event loop closes the generator in a task, since its `finally` clauses can
// suspend. Dropping the body closes one that started outside a loop.
impl Drop for Inner {
    fn drop(&mut self) {
        // Once the thread has dropped the hooks, no loop runs.
        let hooks = HOOKS.try_with(Cell::get).ok().flatten();
        if let Some(hooks) = hooks
            && self.looped.get()
            && !self.closed.get()
            && self
                .body
                .get_mut()
                .as_ref()
                .is_some_and(Suspended::is_started)
        {
            (hooks.dropped)(AsyncGenerator(Rc::new(Self {
                name: self.name,
                body: RefCell::new(self.body.take()),
                running: Cell::new(false),
                closed: Cell::new(false),
                looped: Cell::new(true),
            })));
        }
    }
}

// Whether `error` is how a closed generator ends.
fn ends(error: &Exception) -> bool {
    error.is(ExceptionKind::GeneratorExit) || error.is(ExceptionKind::StopAsyncIteration)
}

fn exhausted() -> Exception {
    Exception::new(ExceptionKind::StopAsyncIteration, "")
}

impl Yields {
    /// Yield `item` from the body of an asynchronous generator, and return what
    /// `asend` sends: `None` when the consumer asks for the next item.
    ///
    /// # Errors
    ///
    /// Raises the exception that the consumer throws, which is
    /// `GeneratorExit` when the generator closes.
    #[inline]
    pub fn produced(&self, item: Value) -> impl Future<Output = Result<Value>> {
        self.produces();
        self.sent(item)
    }

    /// Take the next item of an asynchronous generator, or `None` at its end,
    /// giving `value` to the `yield` where it stopped.
    async fn advance(&self, generator: &AsyncGenerator, value: Value) -> Result<Option<Value>> {
        generator.begin()?;
        self.resume(generator, Resume::Send(value), false).await
    }

    // Run a begun operation to its end. `closing` tells that it is `aclose`.
    async fn resume(
        &self,
        generator: &AsyncGenerator,
        mut resume: Resume,
        closing: bool,
    ) -> Result<Option<Value>> {
        loop {
            let item = match generator.step(resume)? {
                Step::Yielded(item) => return Ok(Some(item)),
                Step::Returned => return Ok(None),
                Step::Awaiting(item) => item,
            };
            resume = forwarded(self.sent(item).await, || generator.interrupt(closing))?;
        }
    }

    /// Take the next item of an asynchronous iterator in an `async for` loop,
    /// or `None` once it raises `StopAsyncIteration`.
    ///
    /// # Errors
    ///
    /// Raises what the iterator raises, and `TypeError` for any other value.
    pub async fn next_item(&self, iterator: &Value) -> Result<Option<Value>> {
        if let Value::AsyncGenerator(generator) = iterator {
            return self.advance(generator, Value::None).await;
        }
        match self.anext(iterator.clone()).await {
            Err(end) if end.is(ExceptionKind::StopAsyncIteration) => Ok(None),
            item => item.map(Some),
        }
    }

    /// Await the next item of an asynchronous iterator, as the built-in
    /// `anext` does.
    ///
    /// # Errors
    ///
    /// Raises `StopAsyncIteration` at the end, and what the iterator raises.
    /// Raises `RuntimeError` for an asynchronous generator that is running, and
    /// `TypeError` for a value that is no asynchronous iterator.
    pub async fn anext(&self, iterator: Value) -> Result<Value> {
        let item = match iterator {
            Value::AsyncGenerator(generator) => {
                return self.asend(generator, Value::None).await;
            }
            Value::Object(object) => object.anext()?,
            _ => None,
        };
        let item = item.ok_or_else(|| raise!(TypeError, "object is not an async iterator"))?;
        self.awaitable(item).await
    }

    /// Await the next item of an asynchronous iterator, or give `default` at
    /// the end, as `anext` with a default does.
    ///
    /// # Errors
    ///
    /// Raises what [`Yields::anext`] raises, except `StopAsyncIteration`.
    pub async fn anext_or(&self, iterator: Value, default: Value) -> Result<Value> {
        Ok(self.next_item(&iterator).await?.unwrap_or(default))
    }

    /// Resume an asynchronous generator, whose `yield` gives `value`, and await
    /// the next item.
    ///
    /// # Errors
    ///
    /// Raises what [`Yields::anext`] raises, and `TypeError` if `value` is not
    /// `None` and the generator has not started.
    pub async fn asend(&self, generator: AsyncGenerator, value: Value) -> Result<Value> {
        // The operation holds the value until it ends.
        let _held = value.clone();
        let item = self.advance(&generator, value).await?;
        item.ok_or_else(exhausted)
    }

    /// Raise what `create` gives where an asynchronous generator stopped, and
    /// await the next item, or `None` if the generator has finished already. A
    /// `StopIteration` that ends a generator before it starts gives its value.
    ///
    /// # Errors
    ///
    /// Raises what [`Yields::anext`] raises, and the exception if the generator
    /// does not handle it or has not started.
    pub async fn athrow(
        &self,
        generator: AsyncGenerator,
        create: impl FnOnce() -> Exception,
    ) -> Result<Value> {
        if generator.is_finished() {
            return Ok(Value::None);
        }
        generator.begin()?;
        if generator.0.closed.get() {
            generator.0.running.set(false);
            return Err(exhausted());
        }
        let exception = create();
        if generator.is_unstarted() {
            generator.finish();
            // A `StopIteration` that no body turns into another error ends the
            // `await` with its value.
            return if exception.is(ExceptionKind::StopIteration) {
                Ok(exception.shared().raisable()?.kept())
            } else {
                Err(exception)
            };
        }
        let item = self.resume(&generator, Resume::Throw(exception), false);
        item.await?.ok_or_else(exhausted)
    }

    /// [`Yields::athrow`] as it was before Python 3.12, where a `StopIteration`
    /// or `StopAsyncIteration` that ends a generator before it starts becomes a
    /// `RuntimeError` too.
    ///
    /// # Errors
    ///
    /// Raises what [`Yields::athrow`] raises, with that replacement.
    pub async fn athrow_replacing_stop(
        &self,
        generator: AsyncGenerator,
        create: impl FnOnce() -> Exception,
    ) -> Result<Value> {
        let unstarted = generator.is_unstarted();
        let create = || {
            let exception = create();
            if unstarted {
                leaked(exception, Kind::AsyncGenerator)
            } else {
                exception
            }
        };
        self.athrow(generator, create).await
    }

    /// Finish an asynchronous generator, running the `finally` clauses around
    /// the `yield` where it stopped.
    ///
    /// # Errors
    ///
    /// Raises what those clauses raise, `RuntimeError` if the generator is
    /// running or yields again, and `StopAsyncIteration` if it did so before.
    pub async fn aclose(&self, generator: AsyncGenerator) -> Result<()> {
        if generator.is_finished() {
            return Ok(());
        }
        generator.begin()?;
        if generator.0.closed.replace(true) {
            generator.0.running.set(false);
            return Err(exhausted());
        }
        if generator.is_unstarted() {
            generator.finish();
            return Ok(());
        }
        let exit = Exception::new(ExceptionKind::GeneratorExit, "");
        match self.resume(&generator, Resume::Throw(exit), true).await {
            Ok(None) => Ok(()),
            Ok(Some(_)) => Err(ignored(Kind::AsyncGenerator)),
            Err(error) if ends(&error) => Ok(()),
            Err(error) => Err(error),
        }
    }
}

/// The asynchronous iterator of `value`, as the built-in `aiter` gives it.
///
/// # Errors
///
/// Raises what the object's `__aiter__` raises, and `TypeError` for a value
/// without one.
pub fn aiter(value: Value) -> Result<Value> {
    let iterator = match value {
        Value::AsyncGenerator(_) => return Ok(value),
        Value::Object(object) => object.aiter()?,
        _ => None,
    };
    iterator.ok_or_else(|| raise!(TypeError, "object is not an async iterable"))
}

impl fmt::Debug for AsyncGenerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

impl PartialEq for AsyncGenerator {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for AsyncGenerator {}

impl Hash for AsyncGenerator {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Rc::as_ptr(&self.0).hash(state);
    }
}
