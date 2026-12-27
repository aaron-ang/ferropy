//! Python comparisons for tagged values: `==` with `CPython`'s identity
//! shortcut, and the ordering operators.
//!
//! `CPython` compares container elements with `PyObject_RichCompareBool`, which
//! treats identical objects as equal before calling `==`. Two distinct
//! containers that contain themselves recurse forever, which `CPython` stops
//! with `RecursionError`. The comparison here walks an explicit stack, so deep
//! nesting cannot overflow the Rust stack, and it raises the same error once a
//! pair of containers recurs inside its own comparison.

use std::cmp::Ordering;

use crate::{
    Exception, ExceptionKind, PyDict, PyList, PyTuple, Result, Value, identity, raise, set,
};

pub(crate) const RECURSION: Exception = Exception::new(
    ExceptionKind::RecursionError,
    "maximum recursion depth exceeded in comparison",
);

/// Report whether two values are the same Python object, where the subset can
/// observe identity. Equal scalars of other kinds compare equal anyway.
pub(crate) fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => identity::same(*x, *y),
        (Value::Complex(x), Value::Complex(y)) => {
            identity::same(x.re, y.re) && identity::same(x.im, y.im)
        }
        (Value::List(x), Value::List(y)) => x.ptr_eq(y),
        (Value::Dict(x), Value::Dict(y)) => x.ptr_eq(y),
        (Value::Tuple(x), Value::Tuple(y)) => x.ptr_eq(y),
        (Value::Set(x), Value::Set(y)) => x.ptr_eq(y),
        (Value::FrozenSet(x), Value::FrozenSet(y)) => x.ptr_eq(y),
        (Value::Object(x), Value::Object(y)) => x.id() == y.id(),
        _ => false,
    }
}

pub(crate) fn scalar_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::None, Value::None) => true,
        (Value::Str(x), Value::Str(y)) => x == y,
        (Value::Bytes(x), Value::Bytes(y)) => x == y,
        (Value::Function(x), Value::Function(y)) => x == y,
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

/// Compare dict keys and set elements. They are hashable, so they nest only
/// through tuples and frozensets, which cannot contain themselves.
pub(crate) fn key_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Tuple(_), Value::Tuple(_)) => set::keys_equal(a, b),
        _ if sets(a, b) => set::keys_equal(a, b),
        _ => same(a, b) || scalar_equal(a, b),
    }
}

enum Frame {
    List(PyList, PyList, usize),
    Tuple(PyTuple, PyTuple, usize),
    Dict(PyDict, PyDict, usize),
}

enum Step {
    Equal(bool),
    Nested(Frame),
}

fn step(a: &Value, b: &Value) -> Step {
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
        (Value::Dict(x), Value::Dict(y)) if x.len() != y.len() => Step::Equal(false),
        (Value::Dict(x), Value::Dict(y)) => Step::Nested(Frame::Dict(x.clone(), y.clone(), 0)),
        // Set elements are hashable, so they cannot contain the set.
        _ if sets(a, b) => Step::Equal(set::equal(a, b)),
        _ => Step::Equal(scalar_equal(a, b)),
    }
}

impl Frame {
    fn pair(&self) -> (*const (), *const ()) {
        match self {
            Self::List(x, y, _) => (x.id(), y.id()),
            Self::Tuple(x, y, _) => (x.id(), y.id()),
            Self::Dict(x, y, _) => (x.id(), y.id()),
        }
    }

    // The element pair the last step compared, or `None` when one tuple ran
    // out first. Only lists and tuples step through their elements in turn.
    fn last(&self) -> Option<(Value, Value)> {
        let pair = |x: Option<&Value>, y: Option<&Value>| x.cloned().zip(y.cloned());
        match self {
            Self::List(x, y, index) => pair(x.items().get(index - 1), y.items().get(index - 1)),
            Self::Tuple(x, y, index) => pair(x.values().get(index - 1), y.values().get(index - 1)),
            Self::Dict(..) => unreachable!("dicts do not order"),
        }
    }

    fn lengths(&self) -> (usize, usize) {
        match self {
            Self::List(x, y, _) => (x.len(), y.len()),
            Self::Tuple(x, y, _) => (x.values().len(), y.values().len()),
            Self::Dict(..) => unreachable!("dicts do not order"),
        }
    }

    fn next(&mut self) -> Option<Step> {
        match self {
            Self::List(left, right, index) => {
                let (left, right) = (left.items(), right.items());
                let pair = (left.get(*index)?, right.get(*index)?);
                *index += 1;
                Some(step(pair.0, pair.1))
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
            Self::Dict(left, right, position) => left.with_entry(right, position, |a, b| {
                b.map_or(Step::Equal(false), |b| step(a, b))
            }),
        }
    }
}

/// Compare two values as Python's `==` does. Only elements match by
/// identity, so a NaN is not equal to itself here.
///
/// # Errors
/// Raises `RecursionError` when the comparison recurs into itself, as it does
/// for two distinct containers that contain themselves.
pub(crate) fn equal(a: &Value, b: &Value) -> Result<bool> {
    run(outer(a, b))
}

/// Compare an element with a value, matching the same object before trying
/// `==`, as `in` and `CPython`'s `PyObject_RichCompareBool` do.
///
/// # Errors
/// Raises `RecursionError` as [`equal`] does.
pub(crate) fn matches(a: &Value, b: &Value) -> Result<bool> {
    run(step(a, b))
}

fn run(first: Step) -> Result<bool> {
    Ok(walk(first)?.is_none())
}

// Compare as `==` does, and return `None` for equal values. For unequal ones,
// return the stack of containers being compared at the first unequal pair,
// whose top frame has just stepped past that pair.
fn walk(first: Step) -> Result<Option<Vec<Frame>>> {
    let mut stack = Vec::new();
    let mut next = first;
    loop {
        match next {
            Step::Nested(frame) => {
                if recurs(&stack, &frame) {
                    return Err(RECURSION);
                }
                stack.push(frame);
            }
            Step::Equal(false) => return Ok(Some(stack)),
            Step::Equal(true) => {}
        }
        next = loop {
            let Some(frame) = stack.last_mut() else {
                return Ok(None);
            };
            if let Some(step) = frame.next() {
                break step;
            }
            stack.pop();
        };
    }
}

// Brent's cycle detection checks one frame per push. Containers cannot
// mutate during comparison, so a repeated pair guarantees infinite recursion.
fn recurs(stack: &[Frame], frame: &Frame) -> bool {
    let depth = stack.len();
    depth > 0 && stack[(1 << depth.ilog2()) - 1].pair() == frame.pair()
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
    fn symbol(self) -> &'static str {
        match self {
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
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
/// pair, so one walk finds both, and the time is linear in the size of the
/// values rather than in the square of their depth.
///
/// # Errors
/// Raises a type error for values that do not support the operator, and
/// `RecursionError` as [`equal`] does.
pub(crate) fn order(a: &Value, b: &Value, op: Order) -> Result<bool> {
    let (mut a, mut b) = (a.clone(), b.clone());
    // Two lists of different lengths are unequal without a walk, so ordering
    // restarts at them. Each pair determines the next, so a repeated pair
    // recurs forever, and Brent's cycle detection compares each pair with a
    // checkpoint.
    let mut checkpoint = None;
    for restarts in 1usize.. {
        let root = match (&a, &b) {
            (Value::List(x), Value::List(y)) => Frame::List(x.clone(), y.clone(), 0),
            (Value::Tuple(x), Value::Tuple(y)) => Frame::Tuple(x.clone(), y.clone(), 0),
            _ => return order_scalars(&a, &b, op),
        };
        let pair = root.pair();
        if checkpoint == Some(pair) {
            return Err(RECURSION);
        }
        if restarts.is_power_of_two() {
            checkpoint = Some(pair);
        }
        let lengths = root.lengths();
        // Only the outermost lists can differ in length and still walk, so
        // a walk that finds no unequal element leaves their lengths to order.
        let Some(stack) = walk(Step::Nested(root))? else {
            return Ok(op.holds(lengths.0.cmp(&lengths.1)));
        };
        // `<` on the containers above a dict descends to it, and dicts do
        // not order.
        if let Some(Frame::Dict(x, y, _)) =
            stack.iter().find(|frame| matches!(frame, Frame::Dict(..)))
        {
            return order_scalars(&x.clone().into(), &y.clone().into(), op);
        }
        let top = stack
            .last()
            .expect("a walk from a container keeps its frame");
        match top.last() {
            Some((x @ Value::List(_), y @ Value::List(_))) => (a, b) = (x, y),
            Some((x, y)) => return order_scalars(&x, &y, op),
            None => {
                let (left, right) = top.lengths();
                return Ok(op.holds(left.cmp(&right)));
            }
        }
    }
    unreachable!("the pairs repeat before the restart count overflows")
}

fn order_scalars(a: &Value, b: &Value, op: Order) -> Result<bool> {
    let unsupported = || {
        raise!(
            TypeError,
            "'{}' not supported between instances of '{}' and '{}'",
            op.symbol(),
            a.type_name(),
            b.type_name()
        )
    };
    match (a, b) {
        (Value::Str(x), Value::Str(y)) => Ok(op.holds(x.cmp(y))),
        (Value::Bytes(x), Value::Bytes(y)) => Ok(x.compare(y, op)),
        (Value::Complex(_), _) | (_, Value::Complex(_)) => Err(unsupported()),
        _ => match (a.as_number(), b.as_number()) {
            (Some(x), Some(y)) => Ok(x.partial_cmp(&y).is_some_and(|o| op.holds(o))),
            _ => Err(unsupported()),
        },
    }
}
