//! Python dicts as shared, insertion-ordered handles.

use std::{
    cell::{Ref, RefCell},
    hash::BuildHasher,
    mem,
    rc::Rc,
    result,
};

use foldhash::fast::RandomState;
use hashbrown::HashTable;
use num_bigint::BigInt;

use crate::{
    Exception, ExceptionKind, PyInt, PyList, PySet, PyTuple, Result, Source, Value,
    compare::{self, Order},
    key::{self, Candidates, Key, Undecided},
    raise,
    truth::Truth,
    value,
};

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

impl View {
    // The class of the iterator over the view.
    pub(crate) fn iterator(self) -> &'static &'static str {
        match self {
            Self::Keys => &"dict_keyiterator",
            Self::Values => &"dict_valueiterator",
            Self::Items => &"dict_itemiterator",
        }
    }

    // The class of what `reversed` makes from the view.
    pub(crate) fn reverse_iterator(self) -> &'static &'static str {
        match self {
            Self::Keys => &"dict_reversekeyiterator",
            Self::Values => &"dict_reversevalueiterator",
            Self::Items => &"dict_reverseitemiterator",
        }
    }
}

/// A Python `dict`. Cloning the handle aliases the same dict, as Python names do.
///
/// Methods that look up a key also raise what a `__hash__` or `__eq__` raises.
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
    // Spreads the Python hashes of the keys over the buckets.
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

    #[inline]
    fn find(&self, key: &Key) -> result::Result<Option<usize>, Undecided> {
        self.find_spread(self.hasher.hash_one(key.hash()), key)
    }

    // Find a key whose hash spreads to `spread`.
    #[inline]
    fn find_spread(&self, spread: u64, key: &Key) -> result::Result<Option<usize>, Undecided> {
        key::probe(|undecided| {
            self.index
                .find(spread, |&position| {
                    self.entry(position).key.matches(key, undecided)
                })
                .copied()
        })
    }

    // The entries whose keys have the hash of `key`.
    fn candidates(&self, key: &Key) -> Candidates {
        let keys = self
            .index
            .iter_hash(self.hasher.hash_one(key.hash()))
            .map(|&position| (position, self.entry(position).key.clone()))
            .filter(|(_, stored)| stored.hash() == key.hash())
            .collect();
        Candidates {
            keys,
            changes: self.changes,
        }
    }

    // Add an entry for a key that the dict lacks.
    fn insert(&mut self, key: Key, value: Value) {
        self.insert_spread(self.hasher.hash_one(key.hash()), key, value);
    }

    fn insert_spread(&mut self, spread: u64, key: Key, value: Value) {
        let Self {
            slots,
            index,
            hasher,
            ..
        } = self;
        index.insert_unique(spread, slots.len(), |&position| {
            hasher.hash_one(filled(slots, position).key.hash())
        });
        slots.push(Some(Entry { key, value }));
        self.len += 1;
        self.changes += 1;
    }

    // Replace the value at `position` and return the old one.
    fn replace(&mut self, position: usize, value: Value) -> Value {
        let entry = self.slots[position]
            .as_mut()
            .expect("the index holds filled slots");
        mem::replace(&mut entry.value, value)
    }

    fn remove(&mut self, position: usize) -> Entry {
        let entry = self.slots[position]
            .take()
            .expect("the index holds filled slots");
        self.index
            .find_entry(self.hasher.hash_one(entry.key.hash()), |&other| {
                other == position
            })
            .expect("the index holds filled slots")
            .remove();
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
        let Self {
            slots,
            index,
            hasher,
            ..
        } = self;
        index.clear();
        let hash = |&position: &usize| hasher.hash_one(filled(slots, position).key.hash());
        for position in 0..slots.len() {
            index.insert_unique(hash(&position), position, hash);
        }
    }

    // The position of the first entry at or after `position`.
    fn next(&self, position: usize) -> Option<usize> {
        let rest = self.slots.get(position..)?;
        Some(position + rest.iter().position(Option::is_some)?)
    }

    // The position of the last entry before `position`, which is where a step
    // back from it starts too.
    fn previous(&self, position: usize) -> Option<(usize, usize)> {
        // A position past the end can remain from before a `popitem`.
        let found = self.slots[..position.min(self.slots.len())]
            .iter()
            .rposition(Option::is_some)?;
        Some((found, found))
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

fn missing(key: &Key) -> Exception {
    Exception::raised(ExceptionKind::KeyError, [key.value().clone()])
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
        // Nothing else can reach the entries until an `__eq__` has to run, so
        // they need no borrow before that.
        let mut pairs = pairs.into_iter();
        while let Some((key, value)) = pairs.next() {
            let key = key_of(key)?;
            let spread = entries.hasher.hash_one(key.hash());
            match entries.find_spread(spread, &key) {
                Ok(Some(position)) => drop(entries.replace(position, value)),
                Ok(None) => entries.insert_spread(spread, key, value),
                Err(Undecided) => {
                    let dict = Self::with_entries(entries);
                    dict.store(key, value)?;
                    dict.extend(pairs)?;
                    return Ok(dict);
                }
            }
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

    // Find the position of `key`, without a borrow while an `__eq__` runs.
    #[inline]
    fn position(&self, key: &Key) -> Result<Option<usize>> {
        if let Ok(found) = self.entries().find(key) {
            return Ok(found);
        }
        let probe = || {
            let entries = self.entries();
            entries
                .find(key)
                .map_err(|Undecided| entries.candidates(key))
        };
        key::find(key, probe, || self.entries().changes)
    }

    /// Look up a hashed key.
    ///
    /// # Errors
    /// Raises what an `__eq__` raises.
    pub(crate) fn value_of(&self, key: &Key) -> Result<Option<Value>> {
        let entries = self.entries();
        if let Ok(found) = entries.find(key) {
            return Ok(found.map(|position| entries.entry(position).value.clone()));
        }
        drop(entries);
        let position = self.position(key)?;
        Ok(position.map(|position| self.entries().entry(position).value.clone()))
    }

    /// Report whether a hashed key is present.
    ///
    /// # Errors
    /// Raises what an `__eq__` raises.
    pub(crate) fn has(&self, key: &Key) -> Result<bool> {
        Ok(self.position(key)?.is_some())
    }

    /// Report whether a hashed key is present, unless an `__eq__` has to decide.
    pub(crate) fn probe(&self, key: &Key) -> result::Result<bool, Undecided> {
        Ok(self.entries().find(key)?.is_some())
    }

    /// Look up `key`, as `dict[key]` does.
    ///
    /// # Errors
    /// Raises a key error for a missing key and a type error for an unhashable key.
    pub fn get(&self, key: Value) -> Result<Value> {
        let key = key_of(key)?;
        self.value_of(&key)?.ok_or_else(|| missing(&key))
    }

    pub(crate) fn find(&self, key: Value) -> Result<Option<Value>> {
        self.value_of(&key_of(key)?)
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
        self.store(key_of(key)?, value)
    }

    pub(crate) fn store(&self, key: Key, value: Value) -> Result<()> {
        let mut entries = self.0.entries.borrow_mut();
        let spread = entries.hasher.hash_one(key.hash());
        match entries.find_spread(spread, &key) {
            Ok(Some(position)) => {
                let old = entries.replace(position, value);
                // Dropping the old value can run `__del__`.
                drop(entries);
                drop(old);
                return Ok(());
            }
            Ok(None) => {
                entries.insert_spread(spread, key, value);
                return Ok(());
            }
            Err(Undecided) => drop(entries),
        }
        match self.position(&key)? {
            // The old value drops after the borrow ends.
            Some(position) => {
                let _old = self.0.entries.borrow_mut().replace(position, value);
            }
            None => self.0.entries.borrow_mut().insert(key, value),
        }
        Ok(())
    }

    /// Insert or replace entries in order.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn extend(&self, pairs: impl IntoIterator<Item = (Value, Value)>) -> Result<()> {
        for (key, value) in pairs {
            self.set(key, value)?;
        }
        Ok(())
    }

    /// Insert or replace the entries of another dict, in its order.
    ///
    /// # Errors
    /// Raises what an `__eq__` raises, and a runtime error if one, or a
    /// `__del__`, adds keys to the other dict or removes them.
    pub fn update(&self, other: &Self) -> Result<()> {
        if self.ptr_eq(other) {
            return Ok(());
        }
        if self.len() == 0 {
            // The keys of a dict differ from each other.
            let mut own = self.0.entries.borrow_mut();
            for entry in other.entries().iter() {
                own.insert(entry.key.clone(), entry.value.clone());
            }
            return Ok(());
        }
        let changes = other.entries().changes;
        let mut next = 0;
        loop {
            let (key, value) = {
                let entries = other.entries();
                let Some(position) = entries.next(next) else {
                    return Ok(());
                };
                next = position + 1;
                let entry = entries.entry(position);
                (entry.key.clone(), entry.value.clone())
            };
            self.store(key, value)?;
            if other.entries().changes != changes {
                return Err(raise!(RuntimeError, "dict mutated during update"));
            }
        }
    }

    /// Remove an entry, as `del d[key]` does. The other entries keep their order.
    ///
    /// # Errors
    /// Raises a key error for a missing key and a type error for an unhashable key.
    pub fn delete(&self, key: Value) -> Result<()> {
        let key = key_of(key)?;
        let Some(position) = self.position(&key)? else {
            return Err(missing(&key));
        };
        let entry = self.0.entries.borrow_mut().remove(position);
        value::release(vec![entry.key.into_value(), entry.value]);
        Ok(())
    }

    /// Create a dict with the items of `keys` as its keys, all with `value`, as
    /// `dict.fromkeys` does.
    ///
    /// # Errors
    /// Raises what the iterable raises, and a type error for an unhashable key.
    pub fn from_keys(keys: Source, value: &Value) -> Result<Self> {
        let dict = Self::new();
        if let Some(keys) = keys.hashed_keys() {
            for key in keys {
                dict.store(key, value.clone())?;
            }
            return Ok(dict);
        }
        for key in keys.start()? {
            dict.set(key?, value.clone())?;
        }
        Ok(dict)
    }

    /// Insert or replace the entries given as `(key, value)` pairs from an
    /// iterable, in order, as `dict.update` does for an iterable. A dict gives
    /// its own entries.
    ///
    /// # Errors
    /// Raises a value error for an item that is not a pair, a type error for an
    /// item that is not iterable, and what the iterable and the keys raise. The
    /// entries before a bad item stay.
    pub fn update_pairs(&self, source: Source) -> Result<()> {
        if let Source::Dict(other) = &source {
            return self.update(other);
        }
        for (index, item) in source.start()?.enumerate() {
            let items = Source::from_value(item?)?
                .start()?
                .collect::<Result<Vec<_>>>()?;
            let [key, value]: [Value; 2] = items.try_into().map_err(|items: Vec<Value>| {
                raise!(
                    ValueError,
                    "dictionary update sequence element #{index} has length {}; 2 is required",
                    items.len()
                )
            })?;
            self.set(key, value)?;
        }
        Ok(())
    }

    /// Insert or replace the entries of an object with a `keys` method, as
    /// `dict.update` does. `item` calls the object's `__getitem__` for each key
    /// of `keys`, which can change meanwhile.
    ///
    /// # Errors
    /// Raises what `item` raises, and a type error for an unhashable
    /// key. The entries before an error stay.
    pub fn update_mapping(
        &self,
        keys: PyList,
        item: impl Fn(Value) -> Result<Value>,
    ) -> Result<()> {
        for key in keys {
            self.set(key.clone(), item(key)?)?;
        }
        Ok(())
    }

    /// Remove every entry, as `dict.clear` does. The removed entries drop after
    /// the borrow ends, since their `__del__` can use the dict.
    pub fn clear(&self) {
        let removed = {
            let mut entries = self.0.entries.borrow_mut();
            if entries.len == 0 {
                return;
            }
            let changes = entries.changes + 1;
            let mut fresh = Entries::new();
            fresh.changes = changes;
            mem::replace(&mut *entries, fresh)
        };
        value::release(
            removed
                .slots
                .into_iter()
                .flatten()
                .flat_map(|entry| [entry.key.into_value(), entry.value])
                .collect(),
        );
    }

    /// Copy the entries into a new dict, as `dict.copy` does.
    ///
    /// # Errors
    /// Raises what [`update`](Self::update) raises.
    pub fn copy(&self) -> Result<Self> {
        let copy = Self::new();
        copy.update(self)?;
        Ok(copy)
    }

    /// Remove `key` and return its value, or return `default` when the key is
    /// missing, as `dict.pop` does.
    ///
    /// # Errors
    /// Raises a key error for a missing key without a default, and a type error
    /// for an unhashable key in a dict that has entries.
    pub fn pop(&self, key: Value, default: Option<Value>) -> Result<Value> {
        // CPython does not hash the key of an empty dict.
        if self.len() == 0 {
            return default.ok_or_else(|| Exception::raised(ExceptionKind::KeyError, [key]));
        }
        let key = key_of(key)?;
        let Some(position) = self.position(&key)? else {
            return default.ok_or_else(|| missing(&key));
        };
        let Entry { key, value, .. } = self.0.entries.borrow_mut().remove(position);
        value::release(vec![key.into_value()]);
        Ok(value)
    }

    /// Remove the last entry and return it as a `(key, value)` tuple, as
    /// `dict.popitem` does.
    ///
    /// # Errors
    /// Raises a key error for an empty dict.
    pub fn popitem(&self) -> Result<Value> {
        let Entry { key, value, .. } = {
            let mut entries = self.0.entries.borrow_mut();
            let Some((position, _)) = entries.previous(entries.slots.len()) else {
                return Err(raise!(KeyError, "popitem(): dictionary is empty"));
            };
            let entry = entries.remove(position);
            // The entries after `position` are holes, so the tail goes at once
            // and the next call does not scan them again.
            entries.slots.truncate(position);
            entry
        };
        Ok(Value::Tuple(PyTuple::new(vec![key.into_value(), value])))
    }

    /// Return the value of `key`, or insert `default` for it and return that,
    /// as `dict.setdefault` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key, and what an `__eq__` raises.
    pub fn setdefault(&self, key: Value, default: Value) -> Result<Value> {
        let key = key_of(key)?;
        if let Some(position) = self.position(&key)? {
            return Ok(self.entries().entry(position).value.clone());
        }
        self.0.entries.borrow_mut().insert(key, default.clone());
        Ok(default)
    }

    /// Report whether `key` is present, as Python's `in` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key.
    pub fn contains(&self, key: &Value) -> Result<bool> {
        self.has(&key_of(key.clone())?)
    }

    /// Report whether `item` is a key and its value, as `in` does for
    /// `dict.items()`.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key, and what an `__eq__` raises.
    pub fn contains_item(&self, item: &Value) -> Result<bool> {
        let Value::Tuple(item) = item else {
            return Ok(false);
        };
        let [key, value] = item.values() else {
            return Ok(false);
        };
        match self.find(key.clone())? {
            Some(found) => compare::matches(&found, value),
            None => Ok(false),
        }
    }

    /// Iterate over a view of the dict in reverse order, as `reversed` does.
    #[must_use]
    pub fn reversed(&self, view: View) -> DictReverse {
        DictReverse(DictIter {
            position: self.entries().slots.len(),
            ..self.view(view)
        })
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
                let (mut key, mut value) = (entry.key.into_value(), entry.value);
                value::take_containers([&mut key, &mut value], out);
            }
        }
    }

    // Apply `f` to the value of the first entry at or after `position` and
    // to the value of the same key in `other`, then move `position` past it.
    // Return the entry instead if an `__eq__` has to find the key.
    pub(crate) fn with_entry<R>(
        &self,
        other: &Self,
        position: &mut usize,
        f: impl FnOnce(&Value, Option<&Value>) -> R,
    ) -> Option<result::Result<R, (Key, Value)>> {
        let entries = self.entries();
        let found = entries.next(*position)?;
        *position = found + 1;
        let entry = entries.entry(found);
        let others = other.entries();
        Some(match others.find(&entry.key) {
            Ok(found) => {
                let value = found.map(|position| &others.entry(position).value);
                Ok(f(&entry.value, value))
            }
            Err(Undecided) => Err((entry.key.clone(), entry.value.clone())),
        })
    }

    // The position of the first entry at or after `position`.
    pub(crate) fn entry_from(&self, position: usize) -> Option<usize> {
        self.entries().next(position)
    }

    // Read the entry at `position`, borrowing the dict only for `f`.
    pub(crate) fn with_entry_at<R>(
        &self,
        position: usize,
        f: impl FnOnce(&Value, &Value) -> R,
    ) -> R {
        let entries = self.entries();
        let entry = entries.entry(position);
        f(entry.key.value(), &entry.value)
    }

    /// The entries as `(key, value)` pairs in order.
    #[must_use]
    pub fn pairs(&self) -> Vec<(Value, Value)> {
        self.entries()
            .iter()
            .map(|entry| (entry.key.value().clone(), entry.value.clone()))
            .collect()
    }

    pub(crate) fn hashed_keys(&self) -> Vec<Key> {
        self.entries()
            .iter()
            .map(|entry| entry.key.clone())
            .collect()
    }

    pub(crate) fn keys(&self) -> Vec<Value> {
        self.entries()
            .iter()
            .map(|entry| entry.key.value().clone())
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

impl DictIter {
    // Yield the entry that `find` gives for the position, along with the
    // position after it.
    fn step(
        &mut self,
        find: impl FnOnce(&Entries, usize) -> Option<(usize, usize)>,
    ) -> Option<Result<Value>> {
        let entries = self.dict.as_ref()?.entries();
        if entries.changes != self.changes {
            return Some(Err(raise!(
                RuntimeError,
                "dictionary keys changed during iteration"
            )));
        }
        let Some((found, position)) = find(&entries, self.position) else {
            drop(entries);
            self.dict = None;
            return None;
        };
        self.position = position;
        let Entry { key, value, .. } = entries.entry(found);
        Some(Ok(match self.view {
            View::Keys => key.value().clone(),
            View::Values => value.clone(),
            View::Items => Value::Tuple(PyTuple::new(vec![key.value().clone(), value.clone()])),
        }))
    }
}

impl Iterator for DictIter {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        self.step(|entries, position| entries.next(position).map(|found| (found, found + 1)))
    }
}

/// An iterator over a dict view from its last entry back, which detects
/// changes to the keys as [`DictIter`] does.
#[derive(Debug)]
pub struct DictReverse(DictIter);

impl Iterator for DictReverse {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        self.0.step(Entries::previous)
    }
}

/// A live view of a Python `dict`: `dict_keys`, `dict_values`, or `dict_items`.
#[derive(Debug, Clone)]
pub struct PyDictView(Rc<DictView>);

#[derive(Debug)]
struct DictView {
    dict: PyDict,
    view: View,
}

impl PyDictView {
    /// Create a live view of `dict`.
    #[must_use]
    pub fn new(dict: PyDict, view: View) -> Self {
        Self(Rc::new(DictView { dict, view }))
    }

    /// Which part of each entry this view exposes.
    #[must_use]
    pub fn kind(&self) -> View {
        self.0.view
    }

    /// The underlying dict.
    #[must_use]
    pub fn dict(&self) -> &PyDict {
        &self.0.dict
    }

    /// Report whether this view is set-like (`dict_keys` or `dict_items`).
    #[must_use]
    pub fn is_set_like(&self) -> bool {
        !matches!(self.0.view, View::Values)
    }

    /// The number of entries in the underlying dict.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.dict.len()
    }

    /// Report whether the underlying dict has no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The number of entries, as `len` reports it.
    #[must_use]
    pub fn length(&self) -> PyInt {
        self.0.dict.length()
    }

    pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn id(&self) -> *const () {
        Rc::as_ptr(&self.0).cast()
    }

    pub(crate) fn type_name(&self) -> &'static str {
        match self.0.view {
            View::Keys => "dict_keys",
            View::Values => "dict_values",
            View::Items => "dict_items",
        }
    }

    /// Iterate over the view in insertion order, raising `RuntimeError` if keys change.
    #[must_use]
    pub fn iter(&self) -> DictIter {
        self.0.dict.view(self.0.view)
    }

    /// Iterate over the view in reverse insertion order, raising `RuntimeError` if keys change.
    #[must_use]
    pub fn reversed(&self) -> DictReverse {
        self.0.dict.reversed(self.0.view)
    }

    pub(crate) fn snapshot(&self) -> Vec<Value> {
        let entries = self.0.dict.entries();
        entries
            .iter()
            .map(|entry| match self.0.view {
                View::Keys => entry.key.value().clone(),
                View::Values => entry.value.clone(),
                View::Items => Value::Tuple(PyTuple::new(vec![
                    entry.key.value().clone(),
                    entry.value.clone(),
                ])),
            })
            .collect()
    }

    /// Report whether `item` is in the view, as `in` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable key in `keys()` or `items()`,
    /// a runtime error if `values()` is mutated during comparison, and what
    /// `__hash__` or `__eq__` raises.
    pub fn contains(&self, item: &Value) -> Result<bool> {
        match self.0.view {
            View::Keys => self.0.dict.contains(item),
            View::Items => self.0.dict.contains_item(item),
            View::Values => {
                for value in self {
                    if compare::matches(&value?, item)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            }
        }
    }

    /// Format the view as Python's `str` and `repr` do.
    ///
    /// # Errors
    /// Raises what formatting an element raises.
    pub fn to_str(&self) -> Result<String> {
        Value::from(self.clone()).repr()
    }

    /// Report whether the view shares no elements with `other`.
    ///
    /// # Errors
    /// Raises a type error if this is a `dict_values` view or on unhashable
    /// elements, and what iterating or comparing raises.
    pub fn isdisjoint(&self, other: Source) -> Result<bool> {
        if !self.is_set_like() {
            return Err(raise!(
                TypeError,
                "'dict_values' object has no attribute 'isdisjoint'"
            ));
        }
        for item in other.start()? {
            if self.contains(&item?)? {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Compare with `other`, as Python's `==` does.
    ///
    /// # Errors
    /// Raises what hashing or `__eq__` raises.
    pub fn equals(&self, other: &Value) -> Result<bool> {
        if !self.is_set_like() {
            return Ok(matches!(other, Value::DictView(v) if self.ptr_eq(v)));
        }
        let Some(other_len) = set_like_len(other) else {
            return Ok(false);
        };
        if self.len() != other_len {
            return Ok(false);
        }
        self.subset_of_value(other)
    }

    /// Order with `other`, as `<`, `<=`, `>`, `>=` do for set-like dict views.
    ///
    /// # Errors
    /// Raises a type error if either operand is not set-like, and what hashing
    /// or `__eq__` raises.
    pub fn compare_set(&self, other: &Value, op: Order) -> Result<bool> {
        let Some(other_len) = set_like_len(other) else {
            return Err(raise!(
                TypeError,
                "'{}' not supported between instances of '{}' and '{}'",
                op.symbol(),
                self.type_name(),
                other.type_name()
            ));
        };
        if !self.is_set_like() {
            return Err(raise!(
                TypeError,
                "'{}' not supported between instances of '{}' and '{}'",
                op.symbol(),
                self.type_name(),
                other.type_name()
            ));
        }
        match op {
            Order::Le => Ok(self.len() <= other_len && self.subset_of_value(other)?),
            Order::Lt => Ok(self.len() < other_len && self.subset_of_value(other)?),
            Order::Ge => Ok(other_len <= self.len() && value_subset_of(other, self)?),
            Order::Gt => Ok(other_len < self.len() && value_subset_of(other, self)?),
        }
    }

    fn subset_of_value(&self, other: &Value) -> Result<bool> {
        for item in self {
            let item = item?;
            let found = match other {
                Value::Set(set) => set.contains(&item)?,
                Value::FrozenSet(set) => set.contains(&item)?,
                Value::DictView(view) => view.contains(&item)?,
                _ => false,
            };
            if !found {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn as_set(&self, op: &str) -> Result<PySet> {
        if !self.is_set_like() {
            return Err(raise!(
                TypeError,
                "unsupported operand type(s) for {op}: 'dict_values'"
            ));
        }
        PySet::from_source(Source::from(self.clone()))
    }

    /// Return `self | other` as a new `set`.
    ///
    /// # Errors
    /// Raises a type error if this is a `dict_values` view or an element is unhashable.
    pub fn union(&self, other: Source) -> Result<PySet> {
        let base = self.as_set("|")?;
        base.union(&mut [other])
    }

    /// Return `self & other` as a new `set`.
    ///
    /// # Errors
    /// Raises a type error if this is a `dict_values` view or an element is unhashable.
    pub fn intersection(&self, other: Source) -> Result<PySet> {
        let base = self.as_set("&")?;
        base.intersection(&mut [other])
    }

    /// Return `self - other` as a new `set`.
    ///
    /// # Errors
    /// Raises a type error if this is a `dict_values` view or an element is unhashable.
    pub fn difference(&self, other: Source) -> Result<PySet> {
        let base = self.as_set("-")?;
        base.difference(&mut [other])
    }

    /// Return `other - self` as a new `set`.
    ///
    /// # Errors
    /// Raises a type error if this is a `dict_values` view or an element is unhashable.
    pub fn rdifference(&self, other: Source) -> Result<PySet> {
        if !self.is_set_like() {
            return Err(raise!(
                TypeError,
                "unsupported operand type(s) for -: 'dict_values'"
            ));
        }
        let base = PySet::from_source(other)?;
        base.difference(&mut [Source::from(self.clone())])
    }

    /// Return `self ^ other` as a new `set`.
    ///
    /// # Errors
    /// Raises a type error if this is a `dict_values` view or an element is unhashable.
    pub fn symmetric_difference(&self, other: Source) -> Result<PySet> {
        let base = self.as_set("^")?;
        base.symmetric_difference(other)
    }

    pub(crate) fn take_unique(&mut self, pending: &mut Vec<Value>) {
        if Rc::strong_count(&self.0) == 1 {
            self.0.dict.clone().take_unique(pending);
        }
    }
}

fn set_like_len(value: &Value) -> Option<usize> {
    match value {
        Value::Set(set) => Some(set.len()),
        Value::FrozenSet(set) => Some(set.len()),
        Value::DictView(view) if view.is_set_like() => Some(view.len()),
        _ => None,
    }
}

fn value_subset_of(value: &Value, target: &PyDictView) -> Result<bool> {
    match value {
        Value::Set(set) => {
            for item in set.clone() {
                if !target.contains(&item?)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Value::FrozenSet(set) => {
            for item in set.clone() {
                if !target.contains(&item?)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Value::DictView(view) if view.is_set_like() => {
            view.subset_of_value(&Value::DictView(target.clone()))
        }
        _ => Ok(false),
    }
}

impl Truth for PyDictView {
    fn truth(&self) -> bool {
        !self.is_empty()
    }
}

impl IntoIterator for PyDictView {
    type Item = Result<Value>;
    type IntoIter = DictIter;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

impl IntoIterator for &PyDictView {
    type Item = Result<Value>;
    type IntoIter = DictIter;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

pub(crate) fn key_of(value: Value) -> Result<Key> {
    Key::stored(value, "a dict key")
}

#[cfg(test)]
mod tests;
