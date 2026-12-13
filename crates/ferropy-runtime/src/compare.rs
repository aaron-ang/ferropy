//! Python `==` for tagged values, with `CPython`'s identity shortcut.
//!
//! `CPython` compares container elements with `PyObject_RichCompareBool`, which
//! treats identical objects as equal before calling `==`. Two distinct
//! containers that contain themselves recurse forever, which `CPython` stops
//! with `RecursionError`. The comparison here walks an explicit stack, so deep
//! nesting cannot overflow the Rust stack, and it raises the same error as soon
//! as a pair of lists or dicts recurs inside its own comparison.

use std::collections::HashSet;

use crate::{PyDict, PyList, PyTuple, Result, RuntimeError, Value, identity};

const RECURSION: RuntimeError =
    RuntimeError::new("RecursionError: maximum recursion depth exceeded in comparison");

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
        _ => false,
    }
}

fn scalar_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::None, Value::None) => true,
        (Value::Str(x), Value::Str(y)) => x == y,
        _ => match (a.as_number(), b.as_number()) {
            (Some(x), Some(y)) => x == y,
            _ => false,
        },
    }
}

/// Compare dict keys. Keys are hashable, so they nest only through tuples,
/// which cannot contain themselves.
pub(crate) fn key_equal(a: &Value, b: &Value) -> bool {
    if same(a, b) {
        return true;
    }
    match (a, b) {
        (Value::Tuple(x), Value::Tuple(y)) => {
            let (x, y) = (x.values(), y.values());
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| key_equal(a, b))
        }
        _ => scalar_equal(a, b),
    }
}

// A pair of containers whose elements are being compared in order.
enum Frame {
    List(PyList, PyList, usize),
    Tuple(PyTuple, PyTuple, usize),
    Dict(PyDict, PyDict, usize),
}

enum Step {
    Equal(bool),
    Nested(Frame),
}

// Compare two elements, matching identical objects first.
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
        _ => Step::Equal(scalar_equal(a, b)),
    }
}

impl Frame {
    // Identify a pair of mutable containers, the only kind that can recur.
    fn pair(&self) -> Option<(*const (), *const ())> {
        match self {
            Self::List(x, y, _) => Some((x.id(), y.id())),
            Self::Dict(x, y, _) => Some((x.id(), y.id())),
            Self::Tuple(..) => None,
        }
    }

    // Compare the next element pair, or return `None` when every pair matched.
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
            Self::Dict(left, right, index) => {
                let i = *index;
                *index += 1;
                left.with_entry(right, i, |a, b| {
                    b.map_or(Step::Equal(false), |b| step(a, b))
                })
            }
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

// Frames this shallow are checked for recurrence by scanning, which avoids
// allocating a set for the common shallow comparison.
const SHALLOW: usize = 32;

fn run(first: Step) -> Result<bool> {
    let mut stack: Vec<Frame> = Vec::new();
    // The container pairs whose comparison is in progress, below the shallow
    // frames. Containers cannot change during a comparison, so meeting a pair
    // again repeats forever.
    let mut deep = HashSet::new();
    let mut next = first;
    loop {
        match next {
            Step::Nested(frame) => {
                if let Some(pair) = frame.pair() {
                    let shallow = &stack[..stack.len().min(SHALLOW)];
                    if shallow.iter().any(|f| f.pair() == Some(pair))
                        || (stack.len() >= SHALLOW && !deep.insert(pair))
                    {
                        return Err(RECURSION);
                    }
                }
                stack.push(frame);
            }
            // Every enclosing comparison needs all of its elements equal.
            Step::Equal(false) => return Ok(false),
            Step::Equal(true) => {}
        }
        next = loop {
            let depth = stack.len();
            let Some(frame) = stack.last_mut() else {
                return Ok(true);
            };
            if let Some(step) = frame.next() {
                break step;
            }
            if depth > SHALLOW
                && let Some(pair) = frame.pair()
            {
                deep.remove(&pair);
            }
            stack.pop();
        };
    }
}
