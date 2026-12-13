//! Python dicts as shared, insertion-ordered handles.

use std::{
    cell::RefCell,
    hash::{Hash, Hasher},
    rc::Rc,
};

use indexmap::IndexMap;
use num_bigint::BigInt;
use num_traits::FromPrimitive;

use crate::{PyInt, PyNumber, PyTuple, Result, RuntimeError, Value, value::write_once};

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
    match value {
        Value::List(_) | Value::Dict(_) => Err(RuntimeError::owned(format!(
            "TypeError: unhashable type: '{}'",
            value.type_name()
        ))),
        Value::Tuple(tuple) => tuple.values().iter().try_for_each(check_hashable),
        _ => Ok(()),
    }
}

// An integral number hashes as the equal integer. Other values hash their bits.
fn hash_number<H: Hasher>(number: &PyNumber, state: &mut H) {
    let real = |f: f64, state: &mut H| {
        if f.is_finite() && f.fract() == 0.0 {
            let n = BigInt::from_f64(f).expect("finite integral floats convert exactly");
            PyInt::from(n).hash(state);
        } else {
            f.to_bits().hash(state);
        }
    };
    match number {
        PyNumber::Bool(b) => PyInt::from(i64::from(*b)).hash(state),
        PyNumber::Int(n) => n.hash(state),
        PyNumber::Float(f) => real(*f, state),
        PyNumber::Complex(z) if z.im == 0.0 => real(z.re, state),
        PyNumber::Complex(z) => {
            z.re.to_bits().hash(state);
            z.im.to_bits().hash(state);
        }
    }
}

fn hash_value<H: Hasher>(value: &Value, state: &mut H) {
    match value {
        Value::None => 0_u8.hash(state),
        Value::Str(s) => {
            1_u8.hash(state);
            s.hash(state);
        }
        Value::Tuple(tuple) => {
            2_u8.hash(state);
            for item in tuple.values() {
                hash_value(item, state);
            }
        }
        number => {
            3_u8.hash(state);
            if let Some(number) = number.as_number() {
                hash_number(&number, state);
            }
        }
    }
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, state: &mut H) {
        hash_value(&self.0, state);
    }
}

impl PartialEq for Key {
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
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
#[derive(Debug, Clone, Default)]
pub struct PyDict(Rc<RefCell<IndexMap<Key, Value>>>);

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
        Err(RuntimeError::owned(format!("KeyError: {}", key.0.repr()?)))
    }

    /// Look up `key`, returning `default` when it is missing, as `dict.get` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn get_or(&self, key: Value, default: Value) -> Result<Value> {
        let key = Key::new(key)?;
        Ok(self.0.borrow().get(&key).cloned().unwrap_or(default))
    }

    /// Insert or replace an entry, keeping the original key and position.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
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
    pub fn to_str(&self) -> Result<String> {
        let mut out = String::new();
        self.write_repr(&mut out, &mut Vec::new())?;
        Ok(out)
    }

    pub(crate) fn keys(&self) -> Vec<Value> {
        self.0.borrow().keys().map(|key| key.0.clone()).collect()
    }

    pub(crate) fn write_repr(&self, out: &mut String, active: &mut Vec<*const ()>) -> Result<()> {
        write_once(
            out,
            active,
            Rc::as_ptr(&self.0).cast(),
            "{...}",
            |out, active| {
                out.push('{');
                for (i, (key, value)) in self.0.borrow().iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    key.0.write_repr(out, active)?;
                    out.push_str(": ");
                    value.write_repr(out, active)?;
                }
                out.push('}');
                Ok(())
            },
        )
    }
}

impl PartialEq for PyDict {
    fn eq(&self, other: &Self) -> bool {
        if Rc::ptr_eq(&self.0, &other.0) {
            return true;
        }
        let (a, b) = (self.0.borrow(), other.0.borrow());
        a.len() == b.len() && a.iter().all(|(key, value)| b.get(key) == Some(value))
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
