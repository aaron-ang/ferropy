//! Python dicts as shared, insertion-ordered handles.

use std::{
    cell::{Ref, RefCell},
    hash::BuildHasher,
    mem,
    rc::Rc,
};

use foldhash::fast::RandomState;
use hashbrown::HashTable;
use num_bigint::BigInt;

use crate::{Exception, PyInt, PyTuple, Result, Value, compare, key::Key, raise, repr, value};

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
#[derive(Debug, Clone)]
pub struct PyDict(Rc<Table>);

#[derive(Debug)]
struct Table {
    entries: RefCell<Entries>,
}

// The entries in insertion order. A deletion leaves a hole, and a removal
// compacts the entries once holes outnumber them, so each removal costs O(1)
// amortized and the slots stay within twice the live entries.
#[derive(Debug)]
struct Entries {
    // Iteration follows insertion order, so the hasher is not observable.
    // foldhash costs a fraction of SipHash. Strings, the keys that come from
    // input, hash with SipHash first, so floods need SipHash collisions.
    hasher: RandomState,
    slots: Vec<Option<Entry>>,
    // The position in `slots` of each entry.
    index: HashTable<usize>,
    len: usize,
    // Counts the insertions of new keys and the removals, which end any
    // iteration in progress.
    changes: u64,
}

#[derive(Debug)]
struct Entry {
    hash: u64,
    key: Key,
    value: Value,
}

impl Entries {
    fn new() -> Self {
        Self {
            hasher: RandomState::default(),
            slots: Vec::new(),
            index: HashTable::new(),
            len: 0,
            changes: 0,
        }
    }

    fn entry(&self, position: usize) -> &Entry {
        filled(&self.slots, position)
    }

    fn find(&self, key: &Key) -> Option<usize> {
        self.find_hashed(self.hasher.hash_one(key), key)
    }

    fn find_hashed(&self, hash: u64, key: &Key) -> Option<usize> {
        self.index
            .find(hash, |&position| self.entry(position).key == *key)
            .copied()
    }

    fn get(&self, key: &Key) -> Option<&Value> {
        self.find(key).map(|position| &self.entry(position).value)
    }

    // Returns the value that `value` replaces.
    fn insert(&mut self, key: Key, value: Value) -> Option<Value> {
        let hash = self.hasher.hash_one(&key);
        if let Some(position) = self.find_hashed(hash, &key) {
            let entry = self.slots[position]
                .as_mut()
                .expect("the index holds filled slots");
            return Some(mem::replace(&mut entry.value, value));
        }
        let Self { slots, index, .. } = self;
        index.insert_unique(hash, slots.len(), |&position| hash_at(slots, position));
        slots.push(Some(Entry { hash, key, value }));
        self.len += 1;
        self.changes += 1;
        None
    }

    fn remove(&mut self, key: &Key) -> Option<Entry> {
        let hash = self.hasher.hash_one(key);
        let Self { slots, index, .. } = self;
        let found = index.find_entry(hash, |&position| filled(slots, position).key == *key);
        let (position, _) = found.ok()?.remove();
        let entry = slots[position].take();
        self.len -= 1;
        self.changes += 1;
        if self.slots.len() - self.len > self.len {
            self.compact();
        }
        entry
    }

    // Drop the holes that deletions left.
    fn compact(&mut self) {
        self.slots.retain(Option::is_some);
        let Self { slots, index, .. } = self;
        index.clear();
        for (position, slot) in slots.iter().enumerate() {
            let hash = slot.as_ref().expect("holes were dropped").hash;
            index.insert_unique(hash, position, |&position| hash_at(slots, position));
        }
    }

    // The position of the first entry at or after `position`.
    fn next(&self, position: usize) -> Option<usize> {
        let rest = self.slots.get(position..)?;
        Some(position + rest.iter().position(Option::is_some)?)
    }

    fn iter(&self) -> impl Iterator<Item = &Entry> {
        self.slots.iter().flatten()
    }
}

fn filled(slots: &[Option<Entry>], position: usize) -> &Entry {
    slots[position]
        .as_ref()
        .expect("the index holds filled slots")
}

fn hash_at(slots: &[Option<Entry>], position: usize) -> u64 {
    filled(slots, position).hash
}

// A failed key repr must not mask the original missing-key exception.
fn missing(key: &Key) -> Exception {
    let text = repr::render(&key.0).unwrap_or_else(|_| "<exception str() failed>".into());
    Exception::missing_key(text)
}

impl Default for PyDict {
    fn default() -> Self {
        Self::new()
    }
}

impl PyDict {
    /// Create an empty dict.
    #[must_use]
    pub fn new() -> Self {
        Self::with_entries(Entries::new())
    }

    /// Create a dict from entries in order, as a dict display does. A later
    /// equal key replaces the value and keeps the first key.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn from_pairs(pairs: Vec<(Value, Value)>) -> Result<Self> {
        let mut entries = Entries::new();
        entries.slots.reserve(pairs.len());
        entries
            .index
            .reserve(pairs.len(), |_| unreachable!("the index is empty"));
        for (key, value) in pairs {
            entries.insert(key_of(key)?, value);
        }
        Ok(Self::with_entries(entries))
    }

    fn with_entries(entries: Entries) -> Self {
        Self(Rc::new(Table {
            entries: RefCell::new(entries),
        }))
    }

    /// The number of entries, as `len` reports it.
    #[must_use]
    pub fn length(&self) -> PyInt {
        BigInt::from(self.len()).into()
    }

    /// Look up `key`, as `dict[key]` does.
    ///
    /// # Errors
    /// Raises a key error for a missing key and a type error for an unhashable key.
    pub fn get(&self, key: Value) -> Result<Value> {
        let key = key_of(key)?;
        if let Some(value) = self.entries().get(&key) {
            return Ok(value.clone());
        }
        Err(missing(&key))
    }

    pub(crate) fn find(&self, key: Value) -> Result<Option<Value>> {
        let key = key_of(key)?;
        Ok(self.entries().get(&key).cloned())
    }

    /// Look up `key`, returning `default` when it is missing, as `dict.get` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    #[inline]
    pub fn get_or(&self, key: Value, default: Value) -> Result<Value> {
        Ok(self.find(key)?.unwrap_or(default))
    }

    /// Insert or replace an entry, keeping the original key and position.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    #[inline]
    pub fn set(&self, key: Value, value: Value) -> Result<()> {
        let key = key_of(key)?;
        // The old value drops after the borrow ends.
        let _old = self.0.entries.borrow_mut().insert(key, value);
        Ok(())
    }

    /// Insert or replace entries in order.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn extend(&self, pairs: Vec<(Value, Value)>) -> Result<()> {
        for (key, value) in pairs {
            self.set(key, value)?;
        }
        Ok(())
    }

    /// Insert or replace the entries of another dict, in its order.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn update(&self, other: &Self) -> Result<()> {
        self.extend(other.pairs())
    }

    /// Remove an entry, as `del d[key]` does. The other entries keep their order.
    ///
    /// # Errors
    /// Raises a key error for a missing key and a type error for an unhashable key.
    pub fn delete(&self, key: Value) -> Result<()> {
        let key = key_of(key)?;
        let removed = self.0.entries.borrow_mut().remove(&key);
        match removed {
            Some(entry) => {
                value::release(vec![entry.key.0, entry.value]);
                Ok(())
            }
            None => Err(missing(&key)),
        }
    }

    /// Report whether `key` is present, as Python's `in` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn contains(&self, key: &Value) -> Result<bool> {
        let key = key_of(key.clone())?;
        Ok(self.entries().find(&key).is_some())
    }

    /// Iterate over one view of the entries in insertion order.
    #[must_use]
    pub fn view(&self, view: View) -> DictIter {
        DictIter {
            dict: Some(self.clone()),
            view,
            position: 0,
            changes: self.entries().changes,
        }
    }

    /// Format the dict as Python's `str` and `repr` do.
    ///
    /// # Errors
    /// Raises a value error for an integer with more than 4300 digits.
    pub fn to_str(&self) -> Result<String> {
        Value::from(self.clone()).repr()
    }

    /// Compare with another dict, as Python's `==` does.
    ///
    /// # Errors
    /// Raises `RecursionError` when comparing dicts that contain themselves.
    pub fn equals(&self, other: &Self) -> Result<bool> {
        compare::equal(&self.clone().into(), &other.clone().into())
    }

    fn entries(&self) -> Ref<'_, Entries> {
        self.0.entries.borrow()
    }

    pub(crate) fn len(&self) -> usize {
        self.entries().len
    }

    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    pub(crate) fn take_unique(&mut self, out: &mut Vec<Value>) {
        if let Some(table) = Rc::get_mut(&mut self.0) {
            for entry in table.entries.get_mut().slots.drain(..).flatten() {
                let (mut key, mut value) = (entry.key.0, entry.value);
                value::take_containers([&mut key, &mut value], out);
            }
        }
    }

    // Apply `f` to the value of the first entry at or after `position` and
    // to the value of the same key in `other`, then move `position` past it.
    pub(crate) fn with_entry<R>(
        &self,
        other: &Self,
        position: &mut usize,
        f: impl FnOnce(&Value, Option<&Value>) -> R,
    ) -> Option<R> {
        let entries = self.entries();
        let found = entries.next(*position)?;
        *position = found + 1;
        let entry = entries.entry(found);
        Some(f(&entry.value, other.entries().get(&entry.key)))
    }

    // Visit alternating keys and values in insertion order, borrowing only
    // until the formatting step has copied a handle or written a scalar. A
    // key moves `position` to its entry, and its value moves past it.
    pub(crate) fn with_item<R>(
        &self,
        index: usize,
        position: &mut usize,
        f: impl FnOnce(&Value) -> R,
    ) -> R {
        let entries = self.entries();
        if index.is_multiple_of(2) {
            *position = entries.next(*position).expect("index within dict");
            f(&entries.entry(*position).key.0)
        } else {
            let value = &entries.entry(*position).value;
            *position += 1;
            f(value)
        }
    }

    pub(crate) fn pairs(&self) -> Vec<(Value, Value)> {
        self.entries()
            .iter()
            .map(|entry| (entry.key.0.clone(), entry.value.clone()))
            .collect()
    }

    pub(crate) fn keys(&self) -> Vec<Value> {
        self.entries()
            .iter()
            .map(|entry| entry.key.0.clone())
            .collect()
    }
}

impl Drop for PyDict {
    fn drop(&mut self) {
        if Rc::strong_count(&self.0) != 1 {
            return;
        }
        let mut values = Vec::new();
        self.take_unique(&mut values);
        value::release(values);
    }
}

/// An iterator over a dict view that detects changes to the keys.
///
/// # Errors
/// Yields a runtime error at the first step after a key was added to or
/// removed from the dict, even if its size is unchanged. Replacing the value
/// of a key is not a change.
#[derive(Debug)]
pub struct DictIter {
    // None once the iteration has ended.
    dict: Option<PyDict>,
    view: View,
    position: usize,
    changes: u64,
}

impl Iterator for DictIter {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        let entries = self.dict.as_ref()?.entries();
        if entries.changes != self.changes {
            return Some(Err(raise!(
                RuntimeError,
                "dictionary keys changed during iteration"
            )));
        }
        let Some(position) = entries.next(self.position) else {
            drop(entries);
            self.dict = None;
            return None;
        };
        self.position = position + 1;
        let Entry { key, value, .. } = entries.entry(position);
        Some(Ok(match self.view {
            View::Keys => key.0.clone(),
            View::Values => value.clone(),
            View::Items => Value::Tuple(PyTuple::new(vec![key.0.clone(), value.clone()])),
        }))
    }
}

fn key_of(value: Value) -> Result<Key> {
    Key::stored(value, "a dict key")
}

#[cfg(test)]
mod tests;
