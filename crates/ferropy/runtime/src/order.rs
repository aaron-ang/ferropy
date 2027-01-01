//! The builtins that order values with Python's `<` and `>`.
//!
//! `min` and `max` compare each value with the best so far, as `CPython`
//! does. Sorting compares by a total order that matches `<` wherever `<` is
//! total and raises nothing, because Rust's sort may panic on any other
//! order, and raises the first error that `<` would have raised. The order
//! of values that `<` leaves unordered, such as NaN, is unspecified. A `key`
//! function runs Python code, once per value and in order, before any
//! comparison.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::mem;

use crate::compare::{self, Order};
use crate::{Exception, PyList, PyNumber, Result, Value, identity, raise};

/// Return the first smallest value, as `min` does.
///
/// # Errors
/// Raises a type error for values that `<` does not order, and a value error
/// when `values` is empty.
pub fn min(values: impl IntoIterator<Item = Result<Value>>) -> Result<Value> {
    first(values, Order::Lt)?.ok_or_else(|| empty("min"))
}

/// Return the first largest value, as `max` does.
///
/// # Errors
/// Raises a type error for values that `>` does not order, and a value error
/// when `values` is empty.
pub fn max(values: impl IntoIterator<Item = Result<Value>>) -> Result<Value> {
    first(values, Order::Gt)?.ok_or_else(|| empty("max"))
}

/// Return the first smallest value, or `default` when there is none.
///
/// # Errors
/// Raises a type error for values that `<` does not order.
pub fn min_or(values: impl IntoIterator<Item = Result<Value>>, default: Value) -> Result<Value> {
    Ok(first(values, Order::Lt)?.unwrap_or(default))
}

/// Return the first largest value, or `default` when there is none.
///
/// # Errors
/// Raises a type error for values that `>` does not order.
pub fn max_or(values: impl IntoIterator<Item = Result<Value>>, default: Value) -> Result<Value> {
    Ok(first(values, Order::Gt)?.unwrap_or(default))
}

// A later value replaces the best so far only when it orders strictly
// `toward` it, so the first of equal values wins.
fn first(values: impl IntoIterator<Item = Result<Value>>, toward: Order) -> Result<Option<Value>> {
    let mut best = None;
    for value in values {
        let value = value?;
        best = match best {
            Some(best) if !compare::order(&value, &best, toward)? => Some(best),
            _ => Some(value),
        };
    }
    Ok(best)
}

/// Return the first value whose key is smallest, as `min` with `key` does.
///
/// # Errors
/// Raises what iterating or `key` raises, a type error for keys that the
/// comparison does not order, and a value error when `values` is empty.
pub fn min_by(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
) -> Result<Value> {
    first_by(values, key, Order::Lt)?.ok_or_else(|| empty("min"))
}

/// Return the first value whose key is largest, as `max` with `key` does.
///
/// # Errors
/// Raises what iterating or `key` raises, a type error for keys that the
/// comparison does not order, and a value error when `values` is empty.
pub fn max_by(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
) -> Result<Value> {
    first_by(values, key, Order::Gt)?.ok_or_else(|| empty("max"))
}

/// Return the first value whose key is smallest, or `default` when there is
/// none.
///
/// # Errors
/// Raises what iterating or `key` raises, and a type error for keys that the
/// comparison does not order.
pub fn min_by_or(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    default: Value,
) -> Result<Value> {
    Ok(first_by(values, key, Order::Lt)?.unwrap_or(default))
}

/// Return the first value whose key is largest, or `default` when there is
/// none.
///
/// # Errors
/// Raises what iterating or `key` raises, and a type error for keys that the
/// comparison does not order.
pub fn max_by_or(
    values: impl IntoIterator<Item = Result<Value>>,
    key: impl FnMut(&Value) -> Result<Value>,
    default: Value,
) -> Result<Value> {
    Ok(first_by(values, key, Order::Gt)?.unwrap_or(default))
}

// Compute each value's key as the value comes, so the key sees the
// iterable as it is then, and keep the first value whose key orders
// strictly `toward` the best so far.
fn first_by(
    values: impl IntoIterator<Item = Result<Value>>,
    mut key: impl FnMut(&Value) -> Result<Value>,
    toward: Order,
) -> Result<Option<Value>> {
    let mut best: Option<(Value, Value)> = None;
    for value in values {
        let value = value?;
        let found = key(&value)?;
        best = match best {
            Some((best, kept)) if !compare::order(&found, &best, toward)? => Some((best, kept)),
            _ => Some((found, value)),
        };
    }
    Ok(best.map(|(_, value)| value))
}

/// Return a new list of the values in order, as `sorted` does. Equal values
/// keep their order, in reverse too.
///
/// # Errors
/// Raises what iterating raises, and a type error for values that `<` does not
/// order.
pub fn sorted(values: impl IntoIterator<Item = Result<Value>>, reverse: bool) -> Result<PyList> {
    let mut values = values.into_iter().collect::<Result<Vec<_>>>()?;
    sort(&mut values, reverse)?;
    Ok(PyList::new(values))
}

/// Return a new list of the values in the order of their keys, as `sorted`
/// with `key` does. Values with equal keys keep their order, in reverse too.
///
/// # Errors
/// Raises what iterating or `key` raises, and a type error for keys that `<`
/// does not order.
pub fn sorted_by(
    values: impl IntoIterator<Item = Result<Value>>,
    reverse: bool,
    key: impl FnMut(&Value) -> Result<Value>,
) -> Result<PyList> {
    let mut values = values.into_iter().collect::<Result<Vec<_>>>()?;
    sort_by(&mut values, reverse, key)?;
    Ok(PyList::new(values))
}

// Compute every key, in order, before comparing any. A key that raises
// leaves the values as they were.
pub(crate) fn sort_by(
    values: &mut [Value],
    reverse: bool,
    key: impl FnMut(&Value) -> Result<Value>,
) -> Result<()> {
    let keys = values.iter().map(key).collect::<Result<Vec<_>>>()?;
    if holds_object(&keys) {
        return merge(values, &keys, reverse);
    }
    let taken = values.iter_mut().map(take);
    let mut keyed = keys.into_iter().zip(taken).collect::<Vec<_>>();
    let mut error = None;
    if reverse {
        keyed.sort_by(|(a, _), (b, _)| total(b, a, &mut error));
    } else {
        keyed.sort_by(|(a, _), (b, _)| total(a, b, &mut error));
    }
    for (slot, (_, value)) in values.iter_mut().zip(keyed) {
        *slot = value;
    }
    error.map_or(Ok(()), Err)
}

pub(crate) fn sort(values: &mut [Value], reverse: bool) -> Result<()> {
    if holds_object(values) {
        let keys = values.to_vec();
        return merge(values, &keys, reverse);
    }
    let mut error = None;
    if reverse {
        values.sort_by(|a, b| total(b, a, &mut error));
    } else {
        values.sort_by(|a, b| total(a, b, &mut error));
    }
    error.map_or(Ok(()), Err)
}

// Report whether a value, or an element of a list or tuple in it, is an
// object, whose `<` may run a program's method. Most values hold no container
// inside another, and the search copies only those that do. It visits each of
// them once, since one can hold itself.
fn holds_object(values: &[Value]) -> bool {
    fn search(items: &[Value], nested: &mut Vec<Value>) -> bool {
        items.iter().any(|item| {
            if matches!(item, Value::List(_) | Value::Tuple(_) | Value::Slice(_)) {
                nested.push(item.clone());
            }
            matches!(item, Value::Object(_))
        })
    }
    let mut nested = Vec::new();
    let found = values.iter().any(|value| match value {
        Value::Object(_) => true,
        Value::List(list) => search(&list.items(), &mut nested),
        Value::Tuple(tuple) => search(tuple.values(), &mut nested),
        Value::Slice(slice) => search(slice.values(), &mut nested),
        _ => false,
    });
    if found {
        return true;
    }
    let mut seen = HashSet::new();
    while let Some(value) = nested.pop() {
        let found = match &value {
            Value::List(list) => seen.insert(list.id()) && search(&list.items(), &mut nested),
            Value::Tuple(tuple) => seen.insert(tuple.id()) && search(tuple.values(), &mut nested),
            Value::Slice(slice) => seen.insert(slice.id()) && search(slice.values(), &mut nested),
            _ => unreachable!("only lists, tuples and slices are nested"),
        };
        if found {
            return true;
        }
    }
    false
}

// Sort `values` by `keys` with a stable merge sort that asks only `<`, which
// may raise and may not be a total order, so it cannot panic as std's sort
// can. A failed comparison leaves every value in place, in some order.
fn merge(values: &mut [Value], keys: &[Value], reverse: bool) -> Result<()> {
    let mut order: Vec<usize> = (0..keys.len()).collect();
    let result = merge_order(&mut order, keys, reverse);
    let sorted: Vec<Value> = order.into_iter().map(|i| take(&mut values[i])).collect();
    for (slot, value) in values.iter_mut().zip(sorted) {
        *slot = value;
    }
    result
}

fn take(slot: &mut Value) -> Value {
    mem::replace(slot, Value::None)
}

// Bottom-up merge sort of the indices of `keys`. A merge takes from the right
// run only when its value orders strictly first, which keeps equal values in
// their order, in reverse too. The indices stay a permutation at every step,
// since a merge replaces its run only once it has finished.
fn merge_order(order: &mut [usize], keys: &[Value], reverse: bool) -> Result<()> {
    let before = |i: usize, j: usize| {
        if reverse {
            compare::order(&keys[j], &keys[i], Order::Lt)
        } else {
            compare::order(&keys[i], &keys[j], Order::Lt)
        }
    };
    let len = order.len();
    let mut width = 1;
    while width < len {
        for start in (0..len).step_by(2 * width) {
            let middle = (start + width).min(len);
            let end = (start + 2 * width).min(len);
            let (mut left, mut right) = (start, middle);
            let mut merged = Vec::with_capacity(end - start);
            while left < middle && right < end {
                if before(order[right], order[left])? {
                    merged.push(order[right]);
                    right += 1;
                } else {
                    merged.push(order[left]);
                    left += 1;
                }
            }
            merged.extend_from_slice(&order[left..middle]);
            merged.extend_from_slice(&order[right..end]);
            order[start..end].copy_from_slice(&merged);
        }
        width *= 2;
    }
    Ok(())
}

// Order two values as `<` does where it is total and raises nothing. A NaN
// orders after every other number, and NaNs order by their identity, so a
// NaN equals only itself, as container comparisons treat it. Values that
// `<` does not compare order by kind, and record the first error.
//
// Lists and tuples compare elements in turn, as `<` on them does, then
// lengths. Elements that are the same object are equal without a walk. A
// NaN without an identity is never the same object as another, so the walk
// stops at an element pair that holds one. Nested sequences wait on an
// explicit stack, so nesting depth is not limited, and a pair of sequences
// that recurs inside its own comparison records `RecursionError`.
fn total(a: &Value, b: &Value, error: &mut Option<Exception>) -> Ordering {
    let mut stack: Vec<(Value, Value, usize)> = Vec::new();
    // The order of the pair just compared, and whether it stopped at a NaN
    // without an identity.
    let mut done = enter(a, b, &mut stack, error);
    loop {
        if let Some((order, anonymous)) = done.take() {
            if stack.is_empty() {
                return order;
            }
            if order.is_ne() || anonymous {
                stack.pop();
                done = Some((order, anonymous));
                continue;
            }
        }
        let (left, right, index) = stack.last_mut().expect("a sequence is being compared");
        let position = *index;
        *index += 1;
        done = if let Some((first, second)) = element(left, position).zip(element(right, position))
        {
            if compare::same(&first, &second) {
                Some((Ordering::Equal, false))
            } else {
                enter(&first, &second, &mut stack, error)
            }
        } else {
            let lengths = length(left).cmp(&length(right));
            stack.pop();
            Some((lengths, false))
        };
        if done.is_none() && stack.len() > 1 && recurs(&stack) {
            if error.is_none() {
                *error = Some(compare::RECURSION);
            }
            return Ordering::Equal;
        }
    }
}

// Start comparing a pair: push two sequences of one kind, or return the
// order of anything else.
fn enter(
    a: &Value,
    b: &Value,
    stack: &mut Vec<(Value, Value, usize)>,
    error: &mut Option<Exception>,
) -> Option<(Ordering, bool)> {
    let order = match (a, b) {
        (Value::Int(x), Value::Int(y)) => x.cmp(y),
        (Value::Str(x), Value::Str(y)) => x.cmp(y),
        (Value::Bytes(x), Value::Bytes(y)) => x.cmp(y),
        (Value::List(_), Value::List(_))
        | (Value::Tuple(_), Value::Tuple(_))
        | (Value::Slice(_), Value::Slice(_)) => {
            stack.push((a.clone(), b.clone(), 0));
            return None;
        }
        (Value::Float(x), Value::Float(y)) if x.is_nan() && y.is_nan() => {
            x.to_bits().cmp(&y.to_bits())
        }
        _ => {
            if let (Some(x), Some(y)) = (real(a), real(b)) {
                x.partial_cmp(&y)
                    .unwrap_or_else(|| is_nan(a).cmp(&is_nan(b)))
            } else {
                if error.is_none() {
                    *error = compare::order(a, b, Order::Lt).err();
                }
                kind(a).cmp(kind(b))
            }
        }
    };
    Some((
        order,
        matches!(a, Value::Float(f) if !identity::same(*f, *f)),
    ))
}

fn element(sequence: &Value, index: usize) -> Option<Value> {
    match sequence {
        Value::List(list) => list.items().get(index).cloned(),
        Value::Tuple(tuple) => tuple.values().get(index).cloned(),
        Value::Slice(slice) => slice.values().get(index).cloned(),
        _ => unreachable!("only sequences are pushed"),
    }
}

fn length(sequence: &Value) -> usize {
    match sequence {
        Value::List(list) => list.len(),
        Value::Tuple(tuple) => tuple.values().len(),
        Value::Slice(slice) => slice.values().len(),
        _ => unreachable!("only sequences are pushed"),
    }
}

fn id(sequence: &Value) -> *const () {
    match sequence {
        Value::List(list) => list.id(),
        Value::Tuple(tuple) => tuple.id(),
        Value::Slice(slice) => slice.id(),
        _ => unreachable!("only sequences are pushed"),
    }
}

// Brent's cycle detection, as `compare` uses it: the newest pair against a
// checkpoint at the last power of two. Nothing changes the sequences while
// they are compared, so a repeated pair recurs forever.
fn recurs(stack: &[(Value, Value, usize)]) -> bool {
    let pair = |(x, y, _): &(Value, Value, usize)| (id(x), id(y));
    let depth = stack.len() - 1;
    pair(&stack[(1 << depth.ilog2()) - 1]) == pair(&stack[depth])
}

// A number that `<` compares with other such numbers.
fn real(value: &Value) -> Option<PyNumber> {
    value
        .as_number()
        .filter(|number| !matches!(number, PyNumber::Complex(_)))
}

fn is_nan(value: &Value) -> bool {
    matches!(value, Value::Float(f) if f.is_nan())
}

// Group values whose order `total` decides by their contents, and tell
// other kinds apart.
fn kind(value: &Value) -> &'static str {
    if real(value).is_some() {
        ""
    } else {
        value.type_name()
    }
}

fn empty(name: &str) -> Exception {
    raise!(ValueError, "{name}() iterable argument is empty")
}
