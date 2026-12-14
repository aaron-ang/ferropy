//! Python dicts as shared, insertion-ordered handles.

use std::{
    cell::RefCell,
    convert::Infallible,
    hash::{self, BuildHasher, Hash, Hasher},
    mem,
    rc::Rc,
    result,
};

use foldhash::fast::RandomState;
use indexmap::IndexMap;
use num_bigint::BigInt;
use num_traits::FromPrimitive;

use crate::{PyInt, PyTuple, Python, Result, RuntimeError, Value, compare, repr, value};

/// A hashable dict key. Equal keys hash equally across `bool`, `int`,
/// `float` and `complex`, as in Python.
#[derive(Debug, Clone)]
struct Key(Value);

impl Key {
    fn new(value: Value) -> Result<Self> {
        check_hashable(&value)?;
        Ok(Self(value))
    }
}

fn check_hashable(value: &Value) -> Result<()> {
    walk(value, |value| match value {
        Value::List(_) | Value::Dict(_) => Err(RuntimeError::owned(format!(
            "TypeError: unhashable type: '{}'",
            value.type_name()
        ))),
        _ => Ok(()),
    })
}

// Visit `value` and its nested tuple elements in preorder, stopping at the
// first error. A heap stack keeps deep keys from overflowing.
fn walk<'a, E>(
    value: &'a Value,
    mut visit: impl FnMut(&'a Value) -> result::Result<(), E>,
) -> result::Result<(), E> {
    visit(value)?;
    match value {
        Value::Tuple(tuple) => walk_items(tuple, visit),
        _ => Ok(()),
    }
}

// Out of line to keep non-tuple keys fast.
#[inline(never)]
fn walk_items<'a, E>(
    tuple: &'a PyTuple,
    mut visit: impl FnMut(&'a Value) -> result::Result<(), E>,
) -> result::Result<(), E> {
    let mut entered = Vec::new();
    let mut items = tuple.values().iter();
    loop {
        let Some(item) = items.next() else {
            match entered.pop() {
                Some(outer) => {
                    items = outer;
                    continue;
                }
                None => return Ok(()),
            }
        };
        visit(item)?;
        if let Value::Tuple(inner) = item {
            // Entering a last element saves no place, so `((x,),)` never
            // allocates.
            let rest = mem::replace(&mut items, inner.values().iter());
            if !rest.as_slice().is_empty() {
                entered.push(rest);
            }
        }
    }
}

// An integral number hashes as the equal integer. Other values hash their bits.
fn hash_real<H: Hasher>(f: f64, state: &mut H) {
    if f.is_finite() && f.fract() == 0.0 {
        let n = BigInt::from_f64(f).expect("finite integral floats convert exactly");
        PyInt::from(n).hash(state);
    } else {
        f.to_bits().hash(state);
    }
}

// Hash a string with SipHash under a key fixed for the thread, as CPython
// does, so input cannot be crafted to collide. foldhash then mixes the
// result like any number.
fn str_hash(s: &str) -> u64 {
    thread_local! {
        static SIP: hash::RandomState = hash::RandomState::new();
    }
    SIP.with(|sip| sip.hash_one(s))
}

// Hash a key's values in preorder. Each tuple adds its length, so
// `((1,), 2)` and `((1, 2),)` hash apart.
fn hash_value<H: Hasher>(value: &Value, state: &mut H) {
    let Ok(()) = walk(value, |value| {
        hash_one(value, state);
        Ok::<(), Infallible>(())
    });
}

// Hash one value, leaving a tuple's elements to the caller.
fn hash_one<H: Hasher>(value: &Value, state: &mut H) {
    match value {
        Value::None => 0_u8.hash(state),
        Value::Str(s) => {
            1_u8.hash(state);
            str_hash(s).hash(state);
        }
        Value::Tuple(tuple) => {
            2_u8.hash(state);
            tuple.values().len().hash(state);
        }
        number => {
            3_u8.hash(state);
            match number {
                Value::Bool(b) => PyInt::from(i64::from(*b)).hash(state),
                Value::Int(n) => n.hash(state),
                Value::Float(f) => hash_real(*f, state),
                Value::Complex(z) if z.im == 0.0 => hash_real(z.re, state),
                Value::Complex(z) => {
                    z.re.to_bits().hash(state);
                    z.im.to_bits().hash(state);
                }
                // Lists and dicts are unhashable, so they never become keys.
                _ => {}
            }
        }
    }
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_value(&self.0, state);
    }
}

// Keys match by identity or equality, as `CPython`'s dict lookup does.
impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        compare::key_equal(&self.0, &other.0)
    }
}

impl Eq for Key {}

/// Which part of each entry a dict iterator yields.
#[derive(Debug, Clone, Copy)]
pub enum View {
    /// Keys, as `dict.keys()` and plain iteration yield.
    Keys,
    /// Values, as `dict.values()` yields.
    Values,
    /// `(key, value)` tuples, as `dict.items()` yields.
    Items,
}

/// A Python `dict`. Cloning the handle aliases the same dict, as Python names do.
// Iteration follows insertion order, so the hasher is not observable.
// foldhash costs a fraction of SipHash. Strings, the keys that come from
// input, hash with SipHash first, so floods need SipHash collisions.
#[derive(Debug, Clone, Default)]
pub struct PyDict(Rc<RefCell<IndexMap<Key, Value, RandomState>>>);

impl PyDict {
    /// Create an empty dict.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Create a dict from entries in order. A later equal key replaces the
    /// value and keeps the first key, as a dict display does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn from_pairs(pairs: Vec<(Value, Value)>) -> Result<Self> {
        let dict = Self::new();
        for (key, value) in pairs {
            dict.set(key, value)?;
        }
        Ok(dict)
    }

    /// The number of entries, as `len` reports it.
    #[must_use]
    pub fn length(&self) -> PyInt {
        BigInt::from(self.0.borrow().len()).into()
    }

    /// Look up `key`, as `dict[key]` does.
    ///
    /// # Errors
    /// Raises a key error for a missing key and a type error for an unhashable key.
    pub fn get(&self, key: Value) -> Result<Value> {
        let key = Key::new(key)?;
        if let Some(value) = self.0.borrow().get(&key) {
            return Ok(value.clone());
        }
        // A failed key repr must not mask the original missing-key exception.
        let text = repr::render(&key.0).unwrap_or_else(|_| "<exception str() failed>".into());
        Err(RuntimeError::owned(format!("KeyError: {text}")))
    }

    /// Look up `key`, returning `default` when it is missing, as `dict.get` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    #[inline]
    pub fn get_or(&self, key: Value, default: Value) -> Result<Value> {
        let key = Key::new(key)?;
        Ok(self.0.borrow().get(&key).cloned().unwrap_or(default))
    }

    /// Insert or replace an entry, keeping the original key and position.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    #[inline]
    pub fn set(&self, key: Value, value: Value) -> Result<()> {
        let key = Key::new(key)?;
        self.0.borrow_mut().insert(key, value);
        Ok(())
    }

    /// Report whether `key` is present, as Python's `in` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn contains(&self, key: &Value) -> Result<bool> {
        let key = Key::new(key.clone())?;
        Ok(self.0.borrow().contains_key(&key))
    }

    /// Iterate over one view of the entries in insertion order.
    #[must_use]
    pub fn view(&self, view: View) -> DictIter {
        DictIter {
            dict: self.clone(),
            view,
            index: 0,
            len: self.0.borrow().len(),
        }
    }

    /// Format the dict as Python's `str` and `repr` do.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    /// Raises a recursion error when container nesting exceeds the repr limit.
    pub fn to_str(&self, python: Python) -> Result<String> {
        Value::from(self.clone()).repr(python)
    }

    /// Compare with another dict, as Python's `==` does.
    ///
    /// # Errors
    /// Raises `RecursionError` when comparing dicts that contain themselves.
    pub fn equals(&self, other: &Self) -> Result<bool> {
        compare::equal(&self.clone().into(), &other.clone().into())
    }

    pub(crate) fn len(&self) -> usize {
        self.0.borrow().len()
    }

    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    // Move the child containers out when this is the last handle.
    pub(crate) fn take_unique(&mut self, out: &mut Vec<Value>) {
        if let Some(entries) = Rc::get_mut(&mut self.0) {
            for (key, mut value) in entries.get_mut().drain(..) {
                let mut key = key.0;
                value::take_containers([&mut key, &mut value], out);
            }
        }
    }

    // Pass entry `index`'s value and the value `other` holds for the same key
    // to `f`, or return `None` past the last entry.
    pub(crate) fn with_entry<R>(
        &self,
        other: &Self,
        index: usize,
        f: impl FnOnce(&Value, Option<&Value>) -> R,
    ) -> Option<R> {
        let entries = self.0.borrow();
        let (key, value) = entries.get_index(index)?;
        Some(f(value, other.0.borrow().get(key)))
    }

    // Visit alternating keys and values in insertion order, borrowing only
    // until the formatting step has copied a handle or written a scalar.
    pub(crate) fn with_item<R>(&self, index: usize, f: impl FnOnce(&Value) -> R) -> R {
        let entries = self.0.borrow();
        let (key, value) = entries.get_index(index / 2).expect("index within dict");
        f(if index.is_multiple_of(2) {
            &key.0
        } else {
            value
        })
    }

    pub(crate) fn keys(&self) -> Vec<Value> {
        self.0.borrow().keys().map(|key| key.0.clone()).collect()
    }
}

impl Drop for PyDict {
    fn drop(&mut self) {
        let mut values = Vec::new();
        self.take_unique(&mut values);
        value::release(values);
    }
}

/// An iterator over a dict view that detects size changes, as `CPython` does.
///
/// # Errors
/// Yields a runtime error when the dict changed size since iteration began.
#[derive(Debug)]
pub struct DictIter {
    dict: PyDict,
    view: View,
    index: usize,
    len: usize,
}

impl Iterator for DictIter {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        let entries = self.dict.0.borrow();
        if entries.len() != self.len {
            return Some(Err(RuntimeError::new(
                "RuntimeError: dictionary changed size during iteration",
            )));
        }
        let (key, value) = entries.get_index(self.index)?;
        self.index += 1;
        Some(Ok(match self.view {
            View::Keys => key.0.clone(),
            View::Values => value.clone(),
            View::Items => Value::Tuple(PyTuple::new(vec![key.0.clone(), value.clone()])),
        }))
    }
}

#[cfg(test)]
mod tests {
    use std::hash::{DefaultHasher, Hash, Hasher};

    use crate::{PyInt, PyTuple, Value};

    use super::Key;

    fn tuple(values: Vec<Value>) -> Value {
        Value::Tuple(PyTuple::new(values))
    }

    fn hash(value: Value) -> u64 {
        let mut state = DefaultHasher::new();
        Key::new(value).expect("hashable").hash(&mut state);
        state.finish()
    }

    #[test]
    fn tuple_shapes_hash_apart() {
        let one = || Value::Int(PyInt::from(1_i64));
        let two = || Value::Int(PyInt::from(2_i64));
        assert_ne!(
            hash(tuple(vec![tuple(vec![one()]), two()])),
            hash(tuple(vec![tuple(vec![one(), two()])])),
        );
        assert_ne!(
            hash(tuple(vec![tuple(vec![tuple(vec![])])])),
            hash(tuple(vec![tuple(vec![]), tuple(vec![])])),
        );
    }
}
