//! Python comparisons for tagged values: `==` with `CPython`'s identity
//! shortcut, and the ordering operators.
//!
//! `CPython` compares container elements with `PyObject_RichCompareBool`, which
//! treats identical objects as equal before calling `==`. Two distinct
//! containers that contain themselves recurse forever, which `CPython` stops
//! with `RecursionError`. The comparison here walks an explicit stack, so deep
//! nesting cannot overflow the Rust stack, and it raises the same error once a
//! pair of containers recurs inside its own comparison. An `__eq__` can end
//! such a comparison by returning something else the next time, or add new
//! containers without end. So once one has run, only the depth decides.

use std::{cmp::Ordering, ptr};

use crate::{
    AnyObject, Exception, ExceptionKind, PyDict, PyList, PySlice, PyTuple, Result, Value, identity,
    key::Key,
    raise,
    set::{self, Found, Search},
};

// `Py_C_RECURSION_LIMIT` of `CPython` 3.12 and 3.13, which bounds nested
// comparisons there. Other releases allow fewer or more.
const RECURSION_LIMIT: usize = 10_000;

pub(crate) const RECURSION: Exception = Exception::new(
    ExceptionKind::RecursionError,
    "maximum recursion depth exceeded in comparison",
);

/// Report whether two values are the same Python object, where the subset can
/// observe identity. Equal scalars of other kinds compare equal anyway.
pub(crate) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::None, Value::None) => true,
        (Value::Float(x), Value::Float(y)) => identity::same(*x, *y),
        (Value::Complex(x), Value::Complex(y)) => {
            identity::same(x.re, y.re) && identity::same(x.im, y.im)
        }
        (Value::List(x), Value::List(y)) => x.ptr_eq(y),
        (Value::Dict(x), Value::Dict(y)) => x.ptr_eq(y),
        (Value::Tuple(x), Value::Tuple(y)) => x.ptr_eq(y),
        (Value::Slice(x), Value::Slice(y)) => x.ptr_eq(y),
        (Value::Set(x), Value::Set(y)) => x.ptr_eq(y),
        (Value::FrozenSet(x), Value::FrozenSet(y)) => x.ptr_eq(y),
        (Value::DictView(x), Value::DictView(y)) => x.ptr_eq(y),
        (Value::Object(x), Value::Object(y)) => x.id() == y.id(),
        (Value::Coroutine(x), Value::Coroutine(y)) => x == y,
        (Value::AsyncGenerator(x), Value::AsyncGenerator(y)) => x == y,
        (Value::Future(x), Value::Future(y)) => x == y,
        (Value::Generator(x), Value::Generator(y)) => x == y,
        (Value::WeakRef(x), Value::WeakRef(y)) => x.ptr_eq(y),
        _ => false,
    }
}

/// Report whether methods of `a` and `b` hold the same object. Python can use
/// one object for equal values of an immutable type, whose identity native code
/// does not keep.
pub(crate) fn same_receiver(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Bool(x), Value::Bool(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Bytes(x), Value::Bytes(y)) => x == y,
        (Value::Range(x), Value::Range(y)) => x == y,
        (Value::Class(x), Value::Class(y)) => x == y,
        _ => same(a, b),
    }
}

/// Report whether an `__eq__` can decide if two values are equal.
pub(crate) fn custom(a: &Value, b: &Value) -> bool {
    let compares = |value: &Value| matches!(value, Value::Object(object) if object.compares());
    compares(a) || compares(b) || matches!((a, b), (Value::WeakRef(_), Value::WeakRef(_)))
}

// Compare with the `__eq__` of the operands, where the right one goes first if
// its class inherits from that of the left one.
fn call(a: &Value, b: &Value) -> Result<bool> {
    if let (Value::WeakRef(x), Value::WeakRef(y)) = (a, b) {
        return x.equals(y);
    }
    call_with(a, b, AnyObject::equals, same)
}

// Compare with the method `hook` of the operands, with `fallback` when neither
// answers. The right operand goes first if its class inherits from that of the
// left one.
fn call_with(
    a: &Value,
    b: &Value,
    hook: fn(&AnyObject, &Value) -> Result<Option<bool>>,
    fallback: fn(&Value, &Value) -> bool,
) -> Result<bool> {
    let inherits = match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            !ptr::eq(x.class(), y.class()) && y.class().inherits(x.class())
        }
        _ => false,
    };
    let (first, second) = if inherits { (b, a) } else { (a, b) };
    for (value, other) in [(first, second), (second, first)] {
        if let Value::Object(object) = value
            && let Some(answer) = hook(object, other)?
        {
            return Ok(answer);
        }
    }
    Ok(fallback(a, b))
}

pub(crate) fn scalar_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::None, Value::None) => true,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Bytes(x), Value::Bytes(y)) => x == y,
        (Value::Range(x), Value::Range(y)) => x == y,
        (Value::Function(x), Value::Function(y)) => x == y,
        (Value::Class(x), Value::Class(y)) => x == y,
        (Value::Coroutine(x), Value::Coroutine(y)) => x == y,
        (Value::AsyncGenerator(x), Value::AsyncGenerator(y)) => x == y,
        (Value::Future(x), Value::Future(y)) => x == y,
        (Value::Generator(x), Value::Generator(y)) => x == y,
        (Value::Int(x), Value::Int(y)) => x == y,
        (Value::Object(_), Value::Object(_)) => same(a, b),
        _ => match (a.as_number(), b.as_number()) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}

fn sets(a: &Value, b: &Value) -> bool {
    matches!(
        (a, b),
        (
            Value::Set(_) | Value::FrozenSet(_),
            Value::Set(_) | Value::FrozenSet(_)
        )
    )
}

/// Compare dict keys and set elements, or return `None` if an `__eq__` has to
/// decide. They are hashable, so they nest only through tuples and frozensets,
/// which cannot contain themselves.
pub(crate) fn key_equal(a: &Value, b: &Value) -> Option<bool> {
    match (a, b) {
        (Value::Tuple(_), Value::Tuple(_)) | (Value::Slice(_), Value::Slice(_)) => {
            set::keys_equal(a, b)
        }
        _ if sets(a, b) => set::keys_equal(a, b),
        _ => simple_equal(a, b),
    }
}

/// Compare two values that hold no others, as [`key_equal`] does.
pub(crate) fn simple_equal(a: &Value, b: &Value) -> Option<bool> {
    if same(a, b) {
        Some(true)
    } else if custom(a, b) {
        None
    } else {
        Some(scalar_equal(a, b))
    }
}

pub(crate) enum Frame {
    List(PyList, PyList, usize),
    Tuple(PyTuple, PyTuple, usize),
    Slice(PySlice, PySlice, usize),
    Dict(PyDict, PyDict, usize),
    // Sets with an element that only an `__eq__` can compare.
    Set(Box<Search>),
}

// What a frame needs next.
enum Progress {
    Step(Step),
    // Whether the containers are equal.
    Done(bool),
}

pub(crate) enum Step {
    Equal(bool),
    Nested(Frame),
    // These can run an `__eq__`, so `walk` takes them once it borrows nothing.
    Called(Value, Value),
    Sets(Value, Value),
    // The value `Value` of the key in a dict, and the dict to find it in.
    Entry(Key, Value, PyDict),
}

/// Start to compare an element with a value, matching the same object before
/// trying `==`. No `__eq__` runs before [`run`].
pub(crate) fn step(a: &Value, b: &Value) -> Step {
    if same(a, b) {
        Step::Equal(true)
    } else {
        outer(a, b)
    }
}

// Compare two values without the identity shortcut, as `==` itself does.
fn outer(a: &Value, b: &Value) -> Step {
    match (a, b) {
        // Lists and dicts of different sizes are unequal without comparing
        // elements. Tuples compare elements first, as `CPython` does.
        (Value::List(x), Value::List(y)) if x.len() != y.len() => Step::Equal(false),
        (Value::List(x), Value::List(y)) => Step::Nested(Frame::List(x.clone(), y.clone(), 0)),
        (Value::Tuple(x), Value::Tuple(y)) => Step::Nested(Frame::Tuple(x.clone(), y.clone(), 0)),
        (Value::Slice(x), Value::Slice(y)) => Step::Nested(Frame::Slice(x.clone(), y.clone(), 0)),
        (Value::Dict(x), Value::Dict(y)) if x.len() != y.len() => Step::Equal(false),
        (Value::Dict(x), Value::Dict(y)) => Step::Nested(Frame::Dict(x.clone(), y.clone(), 0)),
        // Set elements are hashable, so they cannot contain the set.
        _ if sets(a, b) => Step::Sets(a.clone(), b.clone()),
        _ if custom(a, b) => Step::Called(a.clone(), b.clone()),
        _ => Step::Equal(scalar_equal(a, b)),
    }
}

impl Frame {
    // The frame of two lists, two tuples, or two slices, which order by their elements.
    fn sequences(a: &Value, b: &Value) -> Option<Self> {
        match (a, b) {
            (Value::List(x), Value::List(y)) => Some(Self::List(x.clone(), y.clone(), 0)),
            (Value::Tuple(x), Value::Tuple(y)) => Some(Self::Tuple(x.clone(), y.clone(), 0)),
            (Value::Slice(x), Value::Slice(y)) => Some(Self::Slice(x.clone(), y.clone(), 0)),
            _ => None,
        }
    }

    // The containers, except for sets, which cannot contain themselves.
    fn pair(&self) -> Option<(*const (), *const ())> {
        match self {
            Self::List(x, y, _) => Some((x.id(), y.id())),
            Self::Tuple(x, y, _) => Some((x.id(), y.id())),
            Self::Slice(x, y, _) => Some((x.id(), y.id())),
            Self::Dict(x, y, _) => Some((x.id(), y.id())),
            Self::Set(_) => None,
        }
    }

    // The element pair the last step compared, or `None` when one tuple ran
    // out first. Only lists, tuples and slices step through their elements in turn.
    fn last(&self) -> Option<(Value, Value)> {
        let pair = |x: Option<&Value>, y: Option<&Value>| x.cloned().zip(y.cloned());
        match self {
            Self::List(x, y, index) => pair(x.items().get(index - 1), y.items().get(index - 1)),
            Self::Tuple(x, y, index) => pair(x.values().get(index - 1), y.values().get(index - 1)),
            Self::Slice(x, y, index) => pair(x.values().get(index - 1), y.values().get(index - 1)),
            Self::Dict(..) | Self::Set(_) => unreachable!("only sequences order"),
        }
    }

    fn lengths(&self) -> (usize, usize) {
        match self {
            Self::List(x, y, _) => (x.len(), y.len()),
            Self::Tuple(x, y, _) => (x.values().len(), y.values().len()),
            Self::Slice(x, y, _) => (x.values().len(), y.values().len()),
            Self::Dict(..) | Self::Set(_) => unreachable!("only sequences order"),
        }
    }

    // Continue after a pair that was `equal`. Only a set continues after an
    // unequal one, with the next element that has the same hash.
    fn next(&mut self, equal: bool) -> Progress {
        let step = match self {
            Self::List(left, right, index) => {
                let (left, right) = (left.items(), right.items());
                let i = *index;
                *index += 1;
                match (left.get(i), right.get(i)) {
                    (Some(a), Some(b)) => Some(step(a, b)),
                    // An `__eq__` can change the length of a list.
                    _ if left.len() != right.len() => Some(Step::Equal(false)),
                    _ => None,
                }
            }
            Self::Tuple(left, right, index) => {
                let i = *index;
                *index += 1;
                match (left.values().get(i), right.values().get(i)) {
                    (Some(a), Some(b)) => Some(step(a, b)),
                    (None, None) => None,
                    _ => Some(Step::Equal(false)),
                }
            }
            Self::Slice(left, right, index) => {
                let i = *index;
                *index += 1;
                match (left.values().get(i), right.values().get(i)) {
                    (Some(a), Some(b)) => Some(step(a, b)),
                    _ => None,
                }
            }
            Self::Dict(left, right, position) => {
                let found = left.with_entry(right, position, |a, b| {
                    b.map_or(Step::Equal(false), |b| step(a, b))
                });
                found.map(|found| {
                    found.unwrap_or_else(|(key, a)| Step::Entry(key, a, right.clone()))
                })
            }
            Self::Set(search) => match search.resume(equal) {
                Found::Candidate(a, b) => Some(step(&a, &b)),
                Found::All => None,
                Found::Missing => return Progress::Done(false),
            },
        };
        step.map_or(Progress::Done(true), Progress::Step)
    }
}

/// Compare two values as Python's `==` does. Only elements match by
/// identity, so a NaN is not equal to itself here.
///
/// # Errors
/// Raises what an `__eq__` raises, and `RecursionError` when the comparison
/// recurs into itself, as it does for two distinct containers that contain
/// themselves.
pub(crate) fn equal(a: &Value, b: &Value) -> Result<bool> {
    if !matches!(a, Value::Object(_)) && !matches!(b, Value::Object(_)) {
        if let Value::DictView(view) = a {
            return view.equals(b);
        }
        if let Value::DictView(view) = b {
            return view.equals(a);
        }
    }
    run(outer(a, b))
}

/// Compare two values as `!=` does. An object on either side asks its
/// `__ne__`, and otherwise the values are unequal when `==` says so.
///
/// # Errors
/// Raises what a `__ne__` or `__eq__` raises, and `RecursionError` as [`equal`]
/// does.
pub(crate) fn not_equal(a: &Value, b: &Value) -> Result<bool> {
    if matches!(a, Value::Object(_)) || matches!(b, Value::Object(_)) {
        call_with(a, b, AnyObject::not_equals, |a, b| !same(a, b))
    } else {
        Ok(!equal(a, b)?)
    }
}

/// Compare an element with a value, matching the same object before trying
/// `==`, as `in` and `CPython`'s `PyObject_RichCompareBool` do.
///
/// # Errors
/// Raises `RecursionError` as [`equal`] does.
pub(crate) fn matches(a: &Value, b: &Value) -> Result<bool> {
    run(step(a, b))
}

/// Finish the comparison that [`step`] started.
///
/// # Errors
/// Raises as [`equal`] does.
pub(crate) fn run(first: Step) -> Result<bool> {
    Ok(walk(first, &mut false)?.is_none())
}

// Compare as `==` does, and return `None` for equal values. For unequal ones,
// return the stack of containers being compared at the first unequal pair,
// whose top frame has just stepped past that pair. Set `called` once an
// `__eq__` can have run.
fn walk(first: Step, called: &mut bool) -> Result<Option<Vec<Frame>>> {
    let mut stack: Vec<Frame> = Vec::new();
    let mut next = first;
    // Whether a set needed an `__eq__`. The next ones, such as those inside
    // it, probably do too, and trying each without one takes time quadratic
    // in the depth.
    let mut searching = false;
    loop {
        let mut equal = match next {
            Step::Nested(frame) => {
                let endless = if *called {
                    stack.len() >= RECURSION_LIMIT
                } else {
                    recurs(&stack, &frame)
                };
                if endless {
                    return Err(RECURSION);
                }
                stack.push(frame);
                true
            }
            Step::Equal(equal) => equal,
            Step::Called(a, b) => {
                *called = true;
                call(&a, &b)?
            }
            Step::Sets(a, b) => set::equal(&a, &b, !searching).unwrap_or_else(|| {
                searching = true;
                stack.push(Frame::Set(Box::new(Search::new(&a, &b))));
                true
            }),
            Step::Entry(key, a, right) => {
                *called = true;
                let b = right.value_of(&key)?;
                next = b.map_or(Step::Equal(false), |b| step(&a, &b));
                continue;
            }
        };
        next = loop {
            if !equal {
                // An `__eq__` can also have shortened the lists around the
                // pair, which are equal if they now end together before it.
                let resumes = |frame: &Frame| match frame {
                    Frame::Set(_) => true,
                    Frame::List(x, y, index) => *called && x.len() == y.len() && *index > x.len(),
                    Frame::Tuple(..) | Frame::Slice(..) | Frame::Dict(..) => false,
                };
                let Some(position) = stack.iter().rposition(resumes) else {
                    return Ok(Some(stack));
                };
                stack.truncate(position + 1);
            }
            let Some(frame) = stack.last_mut() else {
                return Ok(None);
            };
            match frame.next(equal) {
                Progress::Step(step) => break step,
                Progress::Done(result) => {
                    stack.pop();
                    equal = result;
                }
            }
        };
    }
}

// Brent's cycle detection checks one frame per push. A repeated pair
// guarantees infinite recursion unless an `__eq__` runs in between.
fn recurs(stack: &[Frame], frame: &Frame) -> bool {
    let depth = stack.len();
    depth > 0 && frame.pair().is_some() && stack[(1 << depth.ilog2()) - 1].pair() == frame.pair()
}

/// A Python ordering operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Order {
    /// `<`.
    Lt,
    /// `<=`.
    Le,
    /// `>`.
    Gt,
    /// `>=`.
    Ge,
}

impl Order {
    pub(crate) fn symbol(self) -> &'static str {
        match self {
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
        }
    }

    // The operator that the right operand's method for `self` is, as `b > a`
    // for `a < b`.
    fn reflected(self) -> Self {
        match self {
            Self::Lt => Self::Gt,
            Self::Le => Self::Ge,
            Self::Gt => Self::Lt,
            Self::Ge => Self::Le,
        }
    }

    pub(crate) fn holds(self, ordering: Ordering) -> bool {
        match self {
            Self::Lt => ordering.is_lt(),
            Self::Le => ordering.is_le(),
            Self::Gt => ordering.is_gt(),
            Self::Ge => ordering.is_ge(),
        }
    }
}

/// Order two values as Python's `<`, `<=`, `>` and `>=` do. Lists and tuples
/// compare their first unequal elements, found as `==` finds them, or else
/// their lengths, as `CPython`'s `list_richcompare` and `tuple_richcompare`
/// do.
///
/// Ordering descends along the path that `==` took to the first unequal
/// pair, so unless an `__eq__` runs, one walk finds both, and the time is
/// linear in the size of the values rather than in the square of their depth.
///
/// # Errors
/// Raises a type error for values that do not support the operator, and
/// `RecursionError` as [`equal`] does.
pub(crate) fn order(a: &Value, b: &Value, op: Order) -> Result<bool> {
    let (mut a, mut b) = (a.clone(), b.clone());
    // Two lists of different lengths are unequal without a walk, so ordering
    // restarts at them. Each pair determines the next, so a repeated pair
    // recurs forever unless an `__eq__` runs in between, and Brent's cycle
    // detection compares each pair with a checkpoint.
    let mut checkpoint = None;
    let mut called = false;
    for restarts in 1usize.. {
        let Some(root) = Frame::sequences(&a, &b) else {
            return order_items(&a, &b, op);
        };
        let pair = root.pair();
        let endless = if called {
            restarts >= RECURSION_LIMIT
        } else {
            checkpoint == Some(pair)
        };
        if endless {
            return Err(RECURSION);
        }
        if restarts.is_power_of_two() {
            checkpoint = Some(pair);
        }
        // Only the outermost lists can differ in length and still walk, so
        // a walk that finds no unequal element leaves their lengths to order.
        // An `__eq__` can have changed those.
        let Some(stack) = walk(Step::Nested(root), &mut called)? else {
            let root = Frame::sequences(&a, &b).expect("both are sequences");
            let (left, right) = root.lengths();
            return Ok(op.holds(left.cmp(&right)));
        };
        // `<` on the containers above a dict descends to it, and dicts do
        // not order.
        if !called
            && let Some(Frame::Dict(x, y, _)) =
                stack.iter().find(|frame| matches!(frame, Frame::Dict(..)))
        {
            return order_items(&x.clone().into(), &y.clone().into(), op);
        }
        // An `__eq__` can have changed the containers on that path, so after
        // one, ordering descends a single level and compares again.
        let frame = if called { stack.first() } else { stack.last() };
        let frame = frame.expect("a walk from a container keeps its frame");
        let Some(pair) = frame.last() else {
            let (left, right) = frame.lengths();
            return Ok(op.holds(left.cmp(&right)));
        };
        (a, b) = pair;
    }
    unreachable!("the pairs repeat before the restart count overflows")
}

// Order a pair with an object on either side, asking the methods as `<` does:
// the right operand's first when its class inherits from that of the left
// one, then the left operand's, then the right operand's reflected one. `None`
// when no method answers.
fn order_objects(a: &Value, b: &Value, op: Order) -> Result<Option<bool>> {
    let inherits = match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            !ptr::eq(x.class(), y.class()) && y.class().inherits(x.class())
        }
        _ => false,
    };
    let attempts = if inherits {
        [(b, a, op.reflected()), (a, b, op)]
    } else {
        [(a, b, op), (b, a, op.reflected())]
    };
    for (value, other, op) in attempts {
        if let Value::Object(object) = value
            && let Some(answer) = object.order(other, op)?
        {
            return Ok(Some(answer));
        }
    }
    Ok(None)
}

fn order_items(a: &Value, b: &Value, op: Order) -> Result<bool> {
    let unsupported = || {
        raise!(
            TypeError,
            "'{}' not supported between instances of '{}' and '{}'",
            op.symbol(),
            a.type_name(),
            b.type_name()
        )
    };
    if matches!(a, Value::Object(_)) || matches!(b, Value::Object(_)) {
        return order_objects(a, b, op)?.ok_or_else(unsupported);
    }
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => Ok(op.holds(x.cmp(y))),
        (Value::Bytes(x), Value::Bytes(y)) => Ok(x.compare(y, op)),
        (Value::DictView(view), other) => view.compare_set(other, op),
        (other, Value::DictView(view)) => view.compare_set(other, op.reflected()),
        _ if sets(a, b) => set::order(a, b, op),
        (Value::Complex(_), _) | (_, Value::Complex(_)) => Err(unsupported()),
        _ => match (a.as_number(), b.as_number()) {
            (Some(x), Some(y)) => Ok(x.partial_cmp(&y).is_some_and(|o| op.holds(o))),
            _ => Err(unsupported()),
        },
    }
}
