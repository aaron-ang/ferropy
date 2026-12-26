//! Python dicts as shared, insertion-ordered handles.

use std::{
    cell::{Ref, RefCell},
    hash::BuildHasher,
    rc::Rc,
    vec,
};

use foldhash::fast::RandomState;
use hashbrown::HashTable;
use num_bigint::BigInt;

use crate::{PyInt, PyTuple, Python, Result, RuntimeError, Value, compare, key::Key, repr, value};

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
    // The release whose table growth and key repr the dict follows.
    python: Python,
    entries: RefCell<Entries>,
}

// CPython's compact layout, so that a loop that changes the dict it iterates
// visits the entries CPython's does. A deletion leaves a hole, and only a
// resize compacts the entries, at the insertions where CPython resizes.
#[derive(Debug)]
struct Entries {
    // Iteration follows insertion order, so the hasher is not observable.
    // foldhash costs a fraction of SipHash. Strings, the keys that come from
    // input, hash with SipHash first, so floods need SipHash collisions.
    hasher: RandomState,
    // The release whose table sizes the entries follow.
    python: Python,
    slots: Vec<Option<Entry>>,
    // The position in `slots` of each entry.
    index: HashTable<usize>,
    len: usize,
    // The number of slots CPython's table fills before an insertion resizes it.
    usable: usize,
    // The kind of CPython's table, which its first key decides unless a
    // display presized it.
    kind: Option<Kind>,
    // Counts the insertions of new keys and the removals, which end any
    // iteration in progress.
    changes: u64,
}

// CPython stores a table whose keys are all `str` apart, and resizes it
// before it inserts any other key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Str,
    General,
}

impl Kind {
    fn of(key: &Value) -> Self {
        if matches!(key, Value::Str(_)) {
            Self::Str
        } else {
            Self::General
        }
    }
}

#[derive(Debug)]
struct Entry {
    hash: u64,
    key: Key,
    value: Value,
}

// `PyDict_MINSIZE` and `USABLE_FRACTION` in CPython's `dictobject.c`: the
// smallest table, and the slots a table of `size` buckets fills.
const MIN_SIZE: usize = 8;

fn usable(size: usize) -> usize {
    (size << 1) / 3
}

// The slots of the table that CPython's `calculate_log2_keysize` sizes for
// `min_size` buckets. Before 3.13 it rounds up past a power of two, and past
// the smallest table for fewer than eight buckets.
fn usable_for(min_size: usize, python: Python) -> usize {
    let size = if python >= Python::V3_13 {
        min_size.max(MIN_SIZE).next_power_of_two()
    } else {
        1 << (((min_size | MIN_SIZE) - 1) | (MIN_SIZE - 1)).bit_width()
    };
    usable(size)
}

// CPython's `estimate_log2_keysize`: the table for `len` entries.
fn estimated(len: usize, python: Python) -> usize {
    usable_for((len * 3).div_ceil(2), python)
}

// CPython's compiler builds a display in chunks, and merges each into the
// first. A chunk ends at the pair after it holds half of
// `STACK_USE_GUIDELINE`. It builds a chunk of up to that half in a dict that
// `dict_new_presized` sizes, and a longer one by insertion.
const STACK_USE_GUIDELINE: usize = 30;
const CHUNK: usize = STACK_USE_GUIDELINE / 2 + 2;

impl Entries {
    // An empty table, which its first key gives a kind.
    fn new(python: Python) -> Self {
        Self {
            hasher: RandomState::default(),
            python,
            slots: Vec::new(),
            index: HashTable::new(),
            len: 0,
            usable: usable(MIN_SIZE),
            kind: None,
            changes: 0,
        }
    }

    // The next chunk of a display. `dict_new_presized` leaves the dict of up
    // to five pairs empty, and gives a larger one the kind of all its keys.
    fn chunk(pairs: &mut vec::IntoIter<(Value, Value)>, python: Python) -> Result<Self> {
        let len = pairs.len().min(CHUNK);
        let mut entries = Self::new(python);
        entries.slots.reserve(len);
        entries
            .index
            .reserve(len, |_| unreachable!("the index is empty"));
        if len > usable(MIN_SIZE) && len <= STACK_USE_GUIDELINE / 2 {
            entries.usable = estimated(len, python);
            let all_str = pairs.as_slice()[..len]
                .iter()
                .all(|(key, _)| Kind::of(key) == Kind::Str);
            entries.kind = Some(if all_str { Kind::Str } else { Kind::General });
        }
        for (key, value) in pairs.take(len) {
            entries.insert(Key::stored(key, "a dict key")?, value);
        }
        Ok(entries)
    }

    // Insert the entries of another chunk, which CPython's `dict_merge`
    // makes room for at once when they outnumber the whole table.
    fn merge(&mut self, other: Self) {
        if self.usable < other.len {
            if other.kind != Some(Kind::Str) {
                self.kind = Some(Kind::General);
            }
            self.resize_to(estimated(self.len + other.len, self.python));
        }
        for entry in other.slots.into_iter().flatten() {
            self.insert(entry.key, entry.value);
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

    fn insert(&mut self, key: Key, value: Value) {
        let hash = self.hasher.hash_one(&key);
        if let Some(position) = self.find_hashed(hash, &key) {
            self.slots[position]
                .as_mut()
                .expect("the index holds filled slots")
                .value = value;
            return;
        }
        let kind = Kind::of(&key.0);
        match self.kind {
            None => self.kind = Some(kind),
            Some(Kind::Str) if kind == Kind::General => {
                self.kind = Some(kind);
                self.grow();
            }
            Some(_) => {}
        }
        if self.slots.len() >= self.usable {
            self.grow();
        }
        let Self { slots, index, .. } = self;
        index.insert_unique(hash, slots.len(), |&position| hash_at(slots, position));
        slots.push(Some(Entry { hash, key, value }));
        self.len += 1;
        self.changes += 1;
    }

    fn remove(&mut self, key: &Key) -> Option<Entry> {
        let hash = self.hasher.hash_one(key);
        let Self { slots, index, .. } = self;
        let found = index.find_entry(hash, |&position| filled(slots, position).key == *key);
        let (position, _) = found.ok()?.remove();
        self.len -= 1;
        self.changes += 1;
        slots[position].take()
    }

    // Resize to CPython's `GROWTH_RATE`, three times the entries.
    fn grow(&mut self) {
        self.resize_to(usable_for(self.len * 3, self.python));
    }

    // Take `usable` slots and drop the holes that deletions left.
    fn resize_to(&mut self, usable: usize) {
        self.usable = usable;
        if self.slots.len() == self.len {
            return;
        }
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

impl PyDict {
    /// Create an empty dict whose table grows as it does on `python`.
    #[must_use]
    pub fn new(python: Python) -> Self {
        Self::with_entries(Entries::new(python), python)
    }

    /// Create a dict from entries in order, as a dict display does. A later
    /// equal key replaces the value and keeps the first key.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn from_pairs(pairs: Vec<(Value, Value)>, python: Python) -> Result<Self> {
        let mut pairs = pairs.into_iter();
        let mut entries = Entries::chunk(&mut pairs, python)?;
        while pairs.len() > 0 {
            entries.merge(Entries::chunk(&mut pairs, python)?);
        }
        Ok(Self::with_entries(entries, python))
    }

    fn with_entries(entries: Entries, python: Python) -> Self {
        Self(Rc::new(Table {
            python,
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
        Err(self.missing(&key))
    }

    /// Look up `key`, returning `default` when it is missing, as `dict.get` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    #[inline]
    pub fn get_or(&self, key: Value, default: Value) -> Result<Value> {
        let key = key_of(key)?;
        Ok(self.entries().get(&key).cloned().unwrap_or(default))
    }

    /// Insert or replace an entry, keeping the original key and position.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    #[inline]
    pub fn set(&self, key: Value, value: Value) -> Result<()> {
        let key = key_of(key)?;
        self.0.entries.borrow_mut().insert(key, value);
        Ok(())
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
            None => Err(self.missing(&key)),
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

    // A failed key repr must not mask the original missing-key exception.
    fn missing(&self, key: &Key) -> RuntimeError {
        let text = repr::render(&key.0, self.0.python)
            .unwrap_or_else(|_| "<exception str() failed>".into());
        RuntimeError::owned(format!("KeyError: {text}"))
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
            return Some(Err(RuntimeError::new(
                "RuntimeError: dictionary keys changed during iteration",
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
