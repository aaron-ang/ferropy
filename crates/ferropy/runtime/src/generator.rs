//! Generator expressions as lazy iterators of results. A consumer stops at
//! the first error, as an exception ends a generator; the steps after it
//! would still run if it went on. A generator the program stores, returns or
//! passes is a [`Generator`], which ends at that error itself.
//!
//! The body of a function that yields, or of a generator expression that is a
//! [`Generator`], is a future that the generator polls once per item, so rustc
//! builds the state machine that keeps its variables.

mod asynchronous;
mod coroutine;
mod suspended;

use std::{
    cell::{RefCell, RefMut},
    fmt,
    hash::{Hash, Hasher},
    iter, mem,
    rc::Rc,
};

use self::suspended::{Channel, Kind, Suspended};
pub use self::{
    asynchronous::{AsyncGenerator, aiter},
    coroutine::Coroutine,
    suspended::Yields,
};
pub(crate) use self::{
    asynchronous::{Hooks, WeakGenerator},
    suspended::{Frame, Resume, Stop},
};
use crate::{AnyObject, Class, Exception, ExceptionKind, Result, Value, object::iterate, raise};

/// The items that one step of a generator expression yields.
pub type Items = Box<dyn Iterator<Item = Result<Value>>>;

/// Run one step of a generator expression, yielding its error as the last item.
pub fn generate(step: impl FnOnce() -> Result<Items>) -> Items {
    step().unwrap_or_else(|error| Box::new(iter::once(Err(leaked(error, Kind::Generator)))))
}

// The error that a generator or coroutine raises when its body lets
// `StopIteration` out: Python turns it into `RuntimeError`, which keeps the
// original as its cause. The same goes for the `StopAsyncIteration` of an
// asynchronous generator.
fn leaked(error: Exception, kind: Kind) -> Exception {
    let stop = if error.is(ExceptionKind::StopIteration) {
        "StopIteration"
    } else if matches!(kind, Kind::AsyncGenerator) && error.is(ExceptionKind::StopAsyncIteration) {
        "StopAsyncIteration"
    } else {
        return error;
    };
    raise!(RuntimeError, "{} raised {stop}", kind.name()).caused_by(Some(error))
}

/// The single element of a step that reaches the generator's element.
pub fn yielded(value: Value) -> Items {
    Box::new(iter::once(Ok(value)))
}

/// No items, for a step whose condition fails.
pub fn skipped() -> Items {
    Box::new(iter::empty())
}

/// The items of a nested `for` clause.
pub fn chained(items: impl Iterator<Item = Result<Value>> + 'static) -> Items {
    Box::new(items)
}

type Step = Rc<dyn Fn() -> Option<Result<Value>>>;

enum State {
    Items(Items),
    // The items of a set or dict, which raise again after a change of size.
    Container(Items),
    Body(Suspended),
    // An iterator object, whose `__next__` gives the items.
    Stepping(AnyObject),
    // A builtin such as `zip`, which asks its iterables for an item each time.
    Lazy(Step),
    Finished,
    // An iterator that is no generator and has no items left.
    Exhausted,
}

struct Iteration {
    class: Class,
    // Borrowed while a body runs, so the channel of the body tells how it ends.
    state: RefCell<State>,
    channel: Option<Rc<Channel>>,
}

/// A generator that the program stores, returns or passes: a generator
/// expression, or a call of a function that yields. Every handle advances the
/// same items, so they are consumed once. An error or the last item finishes
/// the generator.
#[derive(Clone)]
pub struct Generator(Rc<Iteration>);

impl Generator {
    /// An iterator of the class named `class` that yields `items` as handles
    /// ask for them.
    #[must_use]
    pub fn new(
        class: &'static &'static str,
        items: impl Iterator<Item = Result<Value>> + 'static,
    ) -> Self {
        Self::iterator(class, State::Items(Box::new(items)))
    }

    /// An iterator of the class named `class` that yields the `items` of a set
    /// or dict. An error does not finish it, since each step after a change of
    /// size raises again.
    pub(crate) fn container(
        class: &'static &'static str,
        items: impl Iterator<Item = Result<Value>> + 'static,
    ) -> Self {
        Self::iterator(class, State::Container(Box::new(items)))
    }

    /// A generator that runs `body`, which starts when a handle asks for the
    /// first item and returns `None`.
    pub fn suspended<F>(body: impl FnOnce(Yields) -> F) -> Self
    where
        F: Future<Output = Result<()>> + 'static,
    {
        Self::body(Suspended::new(Kind::Generator, body))
    }

    /// An iterator of the class named `class` that yields what `step` gives each
    /// time, until it gives `None`. Neither an error nor the end finishes it, so
    /// the next pass asks the same step again, as `CPython` asks an iterable
    /// again after it raised.
    pub fn lazy(
        class: &'static &'static str,
        step: impl Fn() -> Option<Result<Value>> + 'static,
    ) -> Self {
        Self::iterator(class, State::Lazy(Rc::new(step)))
    }

    /// A generator that runs `body` in the same way, for a function that
    /// returns a value.
    pub fn returning<F>(body: impl FnOnce(Yields) -> F) -> Self
    where
        F: Future<Output = Result<Value>> + 'static,
    {
        Self::body(Suspended::new(Kind::Generator, body))
    }

    /// A generator that steps the iterator object `iterator`. Neither an error
    /// nor the end finishes it, since a new pass calls the object's `__iter__`.
    pub(crate) fn stepping(iterator: AnyObject) -> Self {
        let class = Class::Program(iterator.class());
        Self::with(class, State::Stepping(iterator), None)
    }

    fn body(body: Suspended) -> Self {
        let channel = body.channel();
        Self::with(Class::Generator, State::Body(body), Some(channel))
    }

    fn iterator(class: &'static &'static str, state: State) -> Self {
        Self::with(Class::Iterator(class), state, None)
    }

    fn with(class: Class, state: State, channel: Option<Rc<Channel>>) -> Self {
        let state = RefCell::new(state);
        Self(Rc::new(Iteration {
            class,
            state,
            channel,
        }))
    }

    /// The class of the iterator, which is a generator only if the code of the
    /// program yields its items.
    pub(crate) fn class(&self) -> Class {
        self.0.class
    }

    /// The text of the iterator.
    pub(crate) fn repr(&self) -> String {
        format!("<{} object>", self.0.class.name())
    }

    /// Start a pass over the items. A generator that steps an iterator object
    /// calls the object's `__iter__` again, as `iter` does; any other generator
    /// is the same one.
    ///
    /// # Errors
    ///
    /// Raises what `__iter__` raises.
    pub fn restart(&self) -> Result<Self> {
        match self.object() {
            Some(iterator) => iterate(Value::Object(iterator)),
            None => Ok(self.clone()),
        }
    }

    /// The iterator object that the generator steps, if it steps one. No
    /// generator that is running steps an object.
    pub(crate) fn object(&self) -> Option<AnyObject> {
        match &*self.0.state.try_borrow().ok()? {
            State::Stepping(iterator) => Some(iterator.clone()),
            _ => None,
        }
    }

    // Whether the body has ended and drops its variables, which can run code
    // that asks for the generator.
    fn is_ending(&self) -> bool {
        let channel = self.0.channel.as_ref();
        channel.is_some_and(|channel| channel.is_ending())
    }

    /// Take the next item, as the built-in `next` does. The generator stays
    /// usable for the next pass over it. An iterator object raises its own
    /// `StopIteration`, which can have arguments.
    ///
    /// # Errors
    ///
    /// Raises `StopIteration` at the end, with what the generator returns,
    /// what the generator raises, and `ValueError` if the generator is running.
    pub fn next_item(&self) -> Result<Value> {
        if let Some(iterator) = self.object() {
            return iterator.next_item();
        }
        item(self.step(Resume::Next)?)
    }

    /// Take the next item, or `default` at the end, as `next` with a default
    /// does.
    ///
    /// # Errors
    ///
    /// Raises what the generator raises, and `ValueError` if the generator is
    /// running.
    pub fn next_or(&self, default: Value) -> Result<Value> {
        self.clone().next().unwrap_or(Ok(default))
    }

    /// Check that the iterator has `method`, one of `send`, `throw` and `close`.
    /// Where the program expects a generator, a dynamic value or an item of a
    /// container can be another iterator.
    ///
    /// # Errors
    ///
    /// Raises `AttributeError` if this is a built-in iterator, and
    /// `NotImplementedError` if it steps an object, whose class may define the
    /// method.
    pub fn has_method(&self, method: &str) -> Result<()> {
        match self.0.class {
            Class::Generator => Ok(()),
            Class::Program(class) => Err(raise!(
                NotImplementedError,
                "`{method}` of a '{}' object as a generator is not supported",
                class.name
            )),
            class => Err(raise!(
                AttributeError,
                "'{}' object has no attribute '{method}'",
                class.name()
            )),
        }
    }

    /// Resume the generator, whose `yield` gives `value`, and take the next
    /// item.
    ///
    /// # Errors
    ///
    /// Raises what [`Generator::next_item`] raises, and `TypeError` if `value`
    /// is not `None` and the generator has not started.
    pub fn send(&self, value: Value) -> Result<Value> {
        // As in CPython, the call holds the value until the generator stops.
        let _held = value.clone();
        item(self.step(Resume::Send(value))?)
    }

    /// Raise `exception` where the generator stopped, and take the next item.
    ///
    /// # Errors
    ///
    /// Raises what [`Generator::next_item`] raises, and `exception` if the
    /// generator does not handle it, has not started or has finished.
    pub fn throw(&self, exception: Exception) -> Result<Value> {
        item(self.step(Resume::Throw(exception))?)
    }

    /// [`Generator::throw`] as it was before Python 3.12, where a
    /// `StopIteration` that ends a generator before it starts becomes a
    /// `RuntimeError` too.
    ///
    /// # Errors
    ///
    /// Raises what [`Generator::throw`] raises, with that replacement.
    pub fn throw_replacing_stop(&self, exception: Exception) -> Result<Value> {
        let unstarted = self
            .0
            .state
            .try_borrow()
            .is_ok_and(|state| matches!(&*state, State::Body(body) if !body.is_started()));
        self.throw(if unstarted {
            leaked(exception, Kind::Generator)
        } else {
            exception
        })
    }

    fn step(&self, resume: Resume) -> Result<Stop> {
        let Ok(mut state) = self.0.state.try_borrow_mut() else {
            return match resume {
                _ if !self.is_ending() => Err(executing()),
                Resume::Throw(exception) => Err(exception),
                Resume::Next | Resume::Send(_) => Ok(Stop::Returned(Value::None)),
            };
        };
        let State::Body(body) = &mut *state else {
            drop(state);
            return self.step_iterator(resume);
        };
        let step = match resume {
            Resume::Throw(exception) if !body.is_started() => {
                finish(state);
                return Err(exception);
            }
            resume => body.step(resume),
        };
        if !body.is_open() {
            finish(state);
        }
        step
    }

    // Take the next item, or the `StopIteration` with which the iterator's
    // `__next__`, or a function that the iterator calls, ends it.
    fn advance(&self) -> Option<Result<Value>> {
        let state = self.0.state.borrow();
        match &*state {
            State::Stepping(iterator) => {
                let iterator = iterator.clone();
                drop(state);
                Some(iterator.next_item())
            }
            State::Lazy(step) => {
                let step = Rc::clone(step);
                drop(state);
                step()
            }
            _ => {
                drop(state);
                self.clone().next()
            }
        }
    }

    // Resume what is no generator of the program, or has finished.
    fn step_iterator(&self, resume: Resume) -> Result<Stop> {
        match resume {
            Resume::Next | Resume::Send(Value::None) => match self.advance() {
                Some(item) => item.map(Stop::Yielded),
                None => Ok(Stop::Returned(Value::None)),
            },
            Resume::Send(_) if self.is_finished() => Ok(Stop::Returned(Value::None)),
            Resume::Send(_) => Err(raise!(AttributeError, "the iterator has no method `send`")),
            Resume::Throw(exception) => Err(exception),
        }
    }

    // Whether this is a generator of the program that has finished.
    fn is_finished(&self) -> bool {
        let state = self.0.state.try_borrow();
        state.map_or_else(
            |_| self.is_ending(),
            |state| matches!(&*state, State::Finished),
        )
    }

    /// Finish the generator, running the `finally` clauses around the `yield`
    /// where it stopped, and give what it returns there.
    ///
    /// # Errors
    ///
    /// Raises what those clauses raise, or `RuntimeError` if the generator
    /// yields again. Raises `ValueError` if the generator is running.
    pub fn close(&self) -> Result<Value> {
        let Ok(mut state) = self.0.state.try_borrow_mut() else {
            return if self.is_ending() {
                Ok(Value::None)
            } else {
                Err(executing())
            };
        };
        let State::Body(body) = &mut *state else {
            // An iterator that is no generator stays open.
            return Ok(Value::None);
        };
        let result = body.close();
        if !body.is_started() || !body.is_open() {
            finish(state);
        }
        result
    }
}

// Dropping what a generator holds can run code that asks for the generator, so
// the borrow of its state ends first.
fn finish(mut state: RefMut<State>) {
    let end = match &*state {
        State::Body(_) => State::Finished,
        _ => State::Exhausted,
    };
    let finished = mem::replace(&mut *state, end);
    drop(state);
    drop(finished);
}

// The item of a step, or the `StopIteration` that ends the generator.
fn item(stop: Stop) -> Result<Value> {
    match stop {
        Stop::Yielded(item) => Ok(item),
        Stop::Returned(Value::None) => Err(Exception::new(ExceptionKind::StopIteration, "")),
        Stop::Returned(value) => Err(Exception::raised(ExceptionKind::StopIteration, [value])),
    }
}

// An iterator object is the value that it was before the program took it as an
// iterator, so it keeps its identity and its methods.
impl From<Generator> for Value {
    fn from(generator: Generator) -> Self {
        match generator.object() {
            Some(object) => Self::Object(object),
            None => Self::Generator(generator),
        }
    }
}

impl fmt::Debug for Generator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.repr())
    }
}

impl PartialEq for Generator {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for Generator {}

impl Hash for Generator {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Rc::as_ptr(&self.0).hash(state);
    }
}

impl Iterator for Generator {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        let Ok(mut state) = self.0.state.try_borrow_mut() else {
            return (!self.is_ending()).then(|| Err(executing()));
        };
        let item = match &mut *state {
            State::Items(items) => items.next(),
            State::Container(items) => match items.next() {
                Some(item) => return Some(item),
                None => None,
            },
            State::Body(body) => body.next(),
            State::Stepping(iterator) => {
                // The iterator's `__next__` can reach this generator again.
                let iterator = iterator.clone();
                drop(state);
                return iterator.advance().transpose();
            }
            State::Lazy(step) => {
                // The step asks other generators for their items, so no borrow is held.
                let step = Rc::clone(step);
                drop(state);
                return step().filter(|item| !stops(item));
            }
            State::Finished | State::Exhausted => return None,
        };
        if !matches!(item, Some(Ok(_))) {
            finish(state);
        }
        item
    }
}

// Whether a step ends its iterator by raising `StopIteration`, as a function
// that `map` calls can.
fn stops(item: &Result<Value>) -> bool {
    matches!(item, Err(error) if error.is(ExceptionKind::StopIteration))
}

fn executing() -> Exception {
    raise!(ValueError, "generator already executing")
}

#[cfg(test)]
mod tests;
