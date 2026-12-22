//! Python sets and frozensets on a native hash table. Python leaves their
//! iteration order unspecified, so they iterate in the table's own order.

use std::{
    cell::{Cell, Ref, RefCell},
    ops::Deref,
    ptr,
    rc::Rc,
    vec,
};

use hashbrown::{HashTable, hash_table::Entry};
use num_bigint::BigInt;

use crate::{
    PyDict, PyInt, PyTuple, Python, Result, RuntimeError, Value, compare,
    key::{self, Key, Unhashable},
    value,
};

#[derive(Debug, Clone, Default)]
pub(crate) struct Table {
    keys: HashTable<Key>,
    // The bucket after the last one `pop` emptied, so that popping every
    // element scans the table once.
    finger: usize,
}

impl Table {
    fn len(&self) -> usize {
        self.keys.len()
    }

    fn iter(&self) -> impl Iterator<Item = &Key> {
        self.keys.iter()
    }

    fn contains(&self, key: &Key) -> bool {
        self.keys.find(key.shared_hash(), |k| k == key).is_some()
    }

    fn add(&mut self, key: Key) {
        let hash = key.shared_hash();
        if let Entry::Vacant(entry) = self.keys.entry(hash, |k| *k == key, Key::shared_hash) {
            entry.insert(key);
        }
    }

    fn discard(&mut self, key: &Key) -> bool {
        match self.keys.find_entry(key.shared_hash(), |k| k == key) {
            Ok(entry) => {
                entry.remove();
                true
            }
            Err(_) => false,
        }
    }

    fn pop(&mut self) -> Result<Value> {
        let buckets = self.keys.num_buckets();
        let found = (self.finger..buckets)
            .chain(0..self.finger)
            .find(|&i| self.keys.get_bucket(i).is_some());
        let Some(index) = found else {
            return Err(RuntimeError::new("KeyError: 'pop from an empty set'"));
        };
        self.finger = index + 1;
        let entry = self
            .keys
            .get_bucket_entry(index)
            .expect("the bucket is full");
        Ok(entry.remove().0.0)
    }

    fn clear(&mut self) {
        self.keys.clear();
        self.finger = 0;
    }

    fn is_subset(&self, other: &Self) -> bool {
        self.len() <= other.len() && self.iter().all(|key| other.contains(key))
    }

    fn update_iter(
        &mut self,
        values: impl Iterator<Item = Result<Value>>,
        python: Python,
    ) -> Result<()> {
        for value in values {
            self.add(element(value?, python)?);
        }
        Ok(())
    }

    fn update(&mut self, other: Source, python: Python) -> Result<()> {
        match other {
            Source::Set(set) => self.extend(&set.0.borrow()),
            Source::FrozenSet(set) => self.extend(&set.0.table),
            Source::Dict(dict) => {
                for key in dict.keys() {
                    self.add(Key(key));
                }
            }
            Source::Iter(values) => self.update_iter(values, python)?,
        }
        Ok(())
    }

    fn extend(&mut self, other: &Self) {
        for key in other.iter() {
            self.add(key.clone());
        }
    }

    fn keys(&self) -> Vec<Value> {
        self.iter().map(|key| key.0.clone()).collect()
    }

    fn shared_hash(&self) -> i64 {
        let mut sum: u64 = 0;
        for key in self.iter() {
            sum = sum.wrapping_add(key.shared_hash());
        }
        key::shared_hash(&(self.len(), sum)).cast_signed()
    }
}

/// An unhashable element's `TypeError`, as Python 3.14 words it for sets.
fn element_error(name: &str, error: Unhashable, python: Python) -> RuntimeError {
    if python >= Python::V3_14 {
        RuntimeError::owned(format!(
            "TypeError: cannot use '{name}' as a set element (unhashable type: '{}')",
            error.0
        ))
    } else {
        key::unhashable(error)
    }
}

// An element that a set stores, adds, discards or looks up.
fn element(value: Value, python: Python) -> Result<Key> {
    let name = value.type_name();
    Key::checked(value).map_err(|error| element_error(name, error, python))
}

// An element hashed as `hash` does, which `intersection` reports plainly.
fn plain(value: Value) -> Result<Key> {
    Key::checked(value).map_err(key::unhashable)
}

// A set looks up a set key as the equal frozenset.
fn lookup(value: &Value, python: Python) -> Result<Key> {
    if let Value::Set(set) = value {
        let frozen = PyFrozenSet::from_table(set.0.borrow().clone());
        return Ok(Key(Value::FrozenSet(frozen)));
    }
    element(value.clone(), python)
}

/// The other operand of a set method.
pub enum Source {
    /// A `set`.
    Set(PySet),
    /// A `frozenset`.
    FrozenSet(PyFrozenSet),
    /// A `dict`, whose keys are its elements.
    Dict(PyDict),
    /// Any other iterable, consumed in order.
    Iter(Box<dyn Iterator<Item = Result<Value>>>),
}

impl Source {
    /// Iterate over `values`, as Python iterates a list, tuple or string.
    pub fn values(values: impl IntoIterator<Item = Value> + 'static) -> Self {
        Self::Iter(Box::new(values.into_iter().map(Ok)))
    }

    /// Iterate over `values`, stopping at the first error.
    pub fn fallible(values: impl IntoIterator<Item = Result<Value>> + 'static) -> Self {
        Self::Iter(Box::new(values.into_iter()))
    }

    fn table(&self) -> Option<TableRef<'_>> {
        match self {
            Self::Set(set) => Some(TableRef::Cell(set.0.borrow())),
            Self::FrozenSet(set) => Some(TableRef::Plain(&set.0.table)),
            Self::Dict(_) | Self::Iter(_) => None,
        }
    }

    fn id(&self) -> Option<*const ()> {
        match self {
            Self::Set(set) => Some(set.id()),
            Self::FrozenSet(set) => Some(set.id()),
            Self::Dict(_) | Self::Iter(_) => None,
        }
    }

    fn into_values(self) -> Box<dyn Iterator<Item = Result<Value>>> {
        match self {
            Self::Set(set) => Box::new(set.0.borrow().keys().into_iter().map(Ok)),
            Self::FrozenSet(set) => Box::new(set.0.table.keys().into_iter().map(Ok)),
            Self::Dict(dict) => Box::new(dict.keys().into_iter().map(Ok)),
            Self::Iter(values) => values,
        }
    }
}

impl From<PySet> for Source {
    fn from(set: PySet) -> Self {
        Self::Set(set)
    }
}

impl From<PyFrozenSet> for Source {
    fn from(set: PyFrozenSet) -> Self {
        Self::FrozenSet(set)
    }
}

impl From<PyDict> for Source {
    fn from(dict: PyDict) -> Self {
        Self::Dict(dict)
    }
}

enum TableRef<'a> {
    Cell(Ref<'a, Table>),
    Plain(&'a Table),
}

impl Deref for TableRef<'_> {
    type Target = Table;

    fn deref(&self) -> &Table {
        match self {
            Self::Cell(table) => table,
            Self::Plain(table) => table,
        }
    }
}

// The algorithms below read the receiver `so` and return a new table, so
// they serve both kinds of set.

fn intersect(so: &Table, other: &Table) -> Table {
    let (small, large) = if other.len() > so.len() {
        (so, other)
    } else {
        (other, so)
    };
    let mut result = Table::default();
    for key in small.iter() {
        if large.contains(key) {
            result.add(key.clone());
        }
    }
    result
}

// An iterable operand is consumed only until every element of `so` has
// been found, so later elements are neither hashed nor iterated.
fn intersection(so: &Table, id: *const (), other: Source) -> Result<Table> {
    if other.id() == Some(id) {
        return Ok(so.clone());
    }
    if let Some(other) = other.table() {
        return Ok(intersect(so, &other));
    }
    let mut result = Table::default();
    for value in other.into_values() {
        let key = plain(value?)?;
        if so.contains(&key) {
            result.add(key);
            if result.len() >= so.len() {
                break;
            }
        }
    }
    Ok(result)
}

fn intersection_multi(so: &Table, id: *const (), others: Vec<Source>) -> Result<Table> {
    let mut others = others.into_iter();
    let Some(first) = others.next() else {
        return Ok(so.clone());
    };
    let mut result = intersection(so, id, first)?;
    for other in others {
        // A new result is never one of the arguments.
        result = intersection(&result, ptr::null(), other)?;
    }
    Ok(result)
}

// Remove the elements of a distinct `other`.
fn difference_update(so: &mut Table, other: Source, python: Python) -> Result<()> {
    if let Some(table) = other.table() {
        for key in table.iter() {
            so.discard(key);
        }
        return Ok(());
    }
    for value in other.into_values() {
        so.discard(&element(value?, python)?);
    }
    Ok(())
}

fn difference(so: &Table, other: Source, python: Python) -> Result<Table> {
    let mut result = Table::default();
    match &other {
        Source::Set(_) | Source::FrozenSet(_) => {
            let table = other.table().expect("a set operand has a table");
            for key in so.iter() {
                if !table.contains(key) {
                    result.add(key.clone());
                }
            }
        }
        Source::Dict(dict) => {
            for key in so.iter() {
                if !dict.contains(&key.0)? {
                    result.add(key.clone());
                }
            }
        }
        Source::Iter(_) => {
            result = so.clone();
            difference_update(&mut result, other, python)?;
        }
    }
    Ok(result)
}

fn difference_multi(so: &Table, others: Vec<Source>, python: Python) -> Result<Table> {
    let mut others = others.into_iter();
    let Some(first) = others.next() else {
        return Ok(so.clone());
    };
    let mut result = difference(so, first, python)?;
    for other in others {
        difference_update(&mut result, other, python)?;
    }
    Ok(result)
}

// Toggle each key: remove it if present, add it otherwise.
fn toggle(so: &mut Table, keys: impl Iterator<Item = Key>) {
    for key in keys {
        if !so.discard(&key) {
            so.add(key);
        }
    }
}

fn symmetric_difference(so: &Table, other: Source, python: Python) -> Result<Table> {
    let mut result = Table::default();
    result.update(other, python)?;
    toggle(&mut result, so.iter().cloned());
    Ok(result)
}

fn union(so: &Table, id: *const (), others: Vec<Source>, python: Python) -> Result<Table> {
    let mut result = so.clone();
    for other in others {
        if other.id() != Some(id) {
            result.update(other, python)?;
        }
    }
    Ok(result)
}

// From Python 3.12, `issubset` of an iterable intersects with it, so it
// stops early and reports unhashable elements as `hash` does.
fn is_subset(so: &Table, id: *const (), other: Source, python: Python) -> Result<bool> {
    if let Some(table) = other.table() {
        return Ok(so.is_subset(&table));
    }
    if python >= Python::V3_12 {
        return Ok(intersection(so, id, other)?.len() == so.len());
    }
    let mut table = Table::default();
    table.update(other, python)?;
    Ok(so.is_subset(&table))
}

fn is_superset(so: &Table, other: Source, python: Python) -> Result<bool> {
    if let Some(table) = other.table() {
        return Ok(table.is_subset(so));
    }
    for value in other.into_values() {
        if !so.contains(&element(value?, python)?) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_disjoint(so: &Table, id: *const (), other: Source, python: Python) -> Result<bool> {
    if other.id() == Some(id) {
        return Ok(so.len() == 0);
    }
    if let Some(table) = other.table() {
        let (small, large) = if table.len() > so.len() {
            (so, &*table)
        } else {
            (&*table, so)
        };
        return Ok(!small.iter().any(|key| large.contains(key)));
    }
    for value in other.into_values() {
        if so.contains(&element(value?, python)?) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn length(len: usize) -> PyInt {
    BigInt::from(len).into()
}

/// A Python `set`. Cloning the handle aliases the same set.
#[derive(Debug, Clone, Default)]
pub struct PySet(Rc<RefCell<Table>>);

/// A Python `frozenset`, which caches its hash once computed.
#[derive(Debug, Clone, Default)]
pub struct PyFrozenSet(Rc<Frozen>);

#[derive(Debug, Default)]
struct Frozen {
    table: Table,
    hash: Cell<Option<i64>>,
}

macro_rules! shared {
    ($type:ident, $variant:ident, $wrap:expr) => {
        impl $type {
            /// The number of elements, as `len` reports it.
            #[must_use]
            pub fn length(&self) -> PyInt {
                length(self.table().len())
            }

            /// Report whether `key` is an element, as Python's `in` does. A
            /// set key matches the equal frozenset.
            ///
            /// # Errors
            /// Raises a type error for an unhashable key.
            pub fn contains(&self, key: &Value, python: Python) -> Result<bool> {
                let key = lookup(key, python)?;
                Ok(self.table().contains(&key))
            }

            /// Return the elements of the receiver and every other, as
            /// `union` does.
            ///
            /// # Errors
            /// Raises the errors of iterating an operand, and a type error for
            /// an unhashable element.
            pub fn union(&self, others: Vec<Source>, python: Python) -> Result<Self> {
                union(&self.table(), self.id(), others, python).map($wrap)
            }

            /// Return the elements in the receiver and every other, as
            /// `intersection` does.
            ///
            /// # Errors
            /// Raises the errors of iterating an operand, and a type error for
            /// an unhashable element.
            pub fn intersection(&self, others: Vec<Source>) -> Result<Self> {
                intersection_multi(&self.table(), self.id(), others).map($wrap)
            }

            /// Return the elements in the receiver and no other, as
            /// `difference` does.
            ///
            /// # Errors
            /// Raises the errors of iterating an operand, and a type error for
            /// an unhashable element.
            pub fn difference(&self, others: Vec<Source>, python: Python) -> Result<Self> {
                difference_multi(&self.table(), others, python).map($wrap)
            }

            /// Return the elements in exactly one operand, as
            /// `symmetric_difference` does.
            ///
            /// # Errors
            /// Raises the errors of iterating `other`, and a type error for an
            /// unhashable element.
            pub fn symmetric_difference(&self, other: Source, python: Python) -> Result<Self> {
                symmetric_difference(&self.table(), other, python).map($wrap)
            }

            /// Report whether every element is in `other`, as `issubset` does.
            ///
            /// # Errors
            /// Raises the errors of iterating `other`, and a type error for an
            /// unhashable element.
            pub fn is_subset(&self, other: Source, python: Python) -> Result<bool> {
                is_subset(&self.table(), self.id(), other, python)
            }

            /// Report whether every element of `other` is in the receiver, as
            /// `issuperset` does.
            ///
            /// # Errors
            /// Raises the errors of iterating `other`, and a type error for an
            /// unhashable element.
            pub fn is_superset(&self, other: Source, python: Python) -> Result<bool> {
                is_superset(&self.table(), other, python)
            }

            /// Report whether no element is in `other`, as `isdisjoint` does.
            ///
            /// # Errors
            /// Raises the errors of iterating `other`, and a type error for an
            /// unhashable element.
            pub fn is_disjoint(&self, other: Source, python: Python) -> Result<bool> {
                is_disjoint(&self.table(), self.id(), other, python)
            }

            /// Compare with another set, as `==` does.
            #[must_use]
            pub fn equals(&self, other: &Source) -> bool {
                let table = other.table().expect("a set operand has a table");
                let mine = self.table();
                mine.len() == table.len() && mine.is_subset(&table)
            }

            /// Report whether the receiver is a proper subset of `other`, as
            /// `<` does.
            #[must_use]
            pub fn less(&self, other: &Source) -> bool {
                let table = other.table().expect("a set operand has a table");
                let mine = self.table();
                mine.len() < table.len() && mine.is_subset(&table)
            }

            /// Report whether the receiver is a proper superset of `other`, as
            /// `>` does.
            #[must_use]
            pub fn greater(&self, other: &Source) -> bool {
                let table = other.table().expect("a set operand has a table");
                let mine = self.table();
                mine.len() > table.len() && table.is_subset(&mine)
            }

            /// Format the set as Python's `str` and `repr` do.
            ///
            /// # Errors
            /// Raises a value error for an integer with more than 4300 digits.
            /// Raises a recursion error when nesting exceeds the repr limit.
            pub fn to_str(&self, python: Python) -> Result<String> {
                Value::from(self.clone()).repr(python)
            }

            pub(crate) fn keys(&self) -> Vec<Value> {
                self.table().keys()
            }

            pub(crate) fn len(&self) -> usize {
                self.table().len()
            }

            pub(crate) fn id(&self) -> *const () {
                Rc::as_ptr(&self.0).cast()
            }

            pub(crate) fn ptr_eq(&self, other: &Self) -> bool {
                Rc::ptr_eq(&self.0, &other.0)
            }
        }

        impl IntoIterator for $type {
            type Item = Result<Value>;
            type IntoIter = SetIter;

            /// Iterate over the elements in table order.
            fn into_iter(self) -> SetIter {
                let len = Some(self.table().len());
                SetIter {
                    set: Some(Value::from(self)),
                    bucket: 0,
                    len,
                }
            }
        }

        impl From<$type> for Value {
            fn from(set: $type) -> Self {
                Self::$variant(set)
            }
        }
    };
}

impl PySet {
    /// Create an empty set.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn table(&self) -> Ref<'_, Table> {
        self.0.borrow()
    }

    fn wrap(table: Table) -> Self {
        Self(Rc::new(RefCell::new(table)))
    }

    /// Create a set from elements in order, as a set display does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable element.
    pub fn from_values(values: Vec<Value>, python: Python) -> Result<Self> {
        let mut table = Table::default();
        table.update_iter(values.into_iter().map(Ok), python)?;
        Ok(Self::wrap(table))
    }

    /// Create a set from an iterable, as `set(iterable)` does.
    ///
    /// # Errors
    /// Raises the errors of iterating `source`, and a type error for an
    /// unhashable element.
    pub fn from_source(source: Source, python: Python) -> Result<Self> {
        let mut table = Table::default();
        table.update(source, python)?;
        Ok(Self::wrap(table))
    }

    /// Add an element, as `set.add` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable element.
    pub fn add(&self, value: Value, python: Python) -> Result<()> {
        let key = element(value, python)?;
        self.0.borrow_mut().add(key);
        Ok(())
    }

    /// Add the elements of every other, as `set.update` and `|=` do.
    ///
    /// # Errors
    /// Raises the errors of iterating an operand, and a type error for an
    /// unhashable element.
    pub fn update(&self, others: Vec<Source>, python: Python) -> Result<()> {
        for other in others {
            match other {
                // The iterable may iterate the receiver, so each element
                // borrows it only to add.
                Source::Iter(values) => {
                    for value in values {
                        let key = element(value?, python)?;
                        self.0.borrow_mut().add(key);
                    }
                }
                other if other.id() != Some(self.id()) => {
                    self.0.borrow_mut().update(other, python)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Keep only the elements in every other, as `intersection_update` and
    /// `&=` do.
    ///
    /// # Errors
    /// Raises the errors of iterating an operand, and a type error for an
    /// unhashable element.
    pub fn intersection_update(&self, others: Vec<Source>) -> Result<()> {
        let result = intersection_multi(&self.table(), self.id(), others)?;
        *self.0.borrow_mut() = result;
        Ok(())
    }

    /// Remove the elements of every other, as `difference_update` and `-=`
    /// do.
    ///
    /// # Errors
    /// Raises the errors of iterating an operand, and a type error for an
    /// unhashable element.
    pub fn difference_update(&self, others: Vec<Source>, python: Python) -> Result<()> {
        for other in others {
            match other {
                Source::Iter(values) => {
                    for value in values {
                        let key = element(value?, python)?;
                        self.0.borrow_mut().discard(&key);
                    }
                }
                other if other.id() == Some(self.id()) => self.0.borrow_mut().clear(),
                other => difference_update(&mut self.0.borrow_mut(), other, python)?,
            }
        }
        Ok(())
    }

    /// Keep the elements in exactly one operand, as
    /// `symmetric_difference_update` and `^=` do.
    ///
    /// # Errors
    /// Raises the errors of iterating `other`, and a type error for an
    /// unhashable element.
    pub fn symmetric_difference_update(&self, other: Source, python: Python) -> Result<()> {
        if other.id() == Some(self.id()) {
            self.0.borrow_mut().clear();
            return Ok(());
        }
        // Collect `other` first, since an iterable may iterate the receiver.
        let mut table = Table::default();
        table.update(other, python)?;
        toggle(&mut self.0.borrow_mut(), table.keys.into_iter());
        Ok(())
    }

    /// Remove an element if present, as `set.discard` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable element.
    pub fn discard(&self, key: &Value, python: Python) -> Result<()> {
        let key = lookup(key, python)?;
        self.0.borrow_mut().discard(&key);
        Ok(())
    }

    /// Remove an element, as `set.remove` does.
    ///
    /// # Errors
    /// Raises a key error for a missing element and a type error for an
    /// unhashable one.
    pub fn remove(&self, key: &Value, python: Python) -> Result<()> {
        let found = lookup(key, python)?;
        if self.0.borrow_mut().discard(&found) {
            return Ok(());
        }
        let text = key.repr(python)?;
        Err(RuntimeError::owned(format!("KeyError: {text}")))
    }

    /// Remove and return an element, as `set.pop` does.
    ///
    /// # Errors
    /// Raises a key error for an empty set.
    pub fn pop(&self) -> Result<Value> {
        self.0.borrow_mut().pop()
    }

    /// Remove every element, as `set.clear` does.
    pub fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    /// Copy the set, as `set.copy` and `set(s)` do.
    #[must_use]
    pub fn copy(&self) -> Self {
        Self::wrap(self.table().clone())
    }

    pub(crate) fn take_unique(&mut self, out: &mut Vec<Value>) {
        if let Some(table) = Rc::get_mut(&mut self.0) {
            take_keys(&mut table.get_mut().keys, out);
        }
    }
}

shared!(PySet, Set, PySet::wrap);

impl PyFrozenSet {
    fn table(&self) -> &Table {
        &self.0.table
    }

    fn from_table(table: Table) -> Self {
        Self(Rc::new(Frozen {
            table,
            hash: Cell::new(None),
        }))
    }

    /// Create a frozenset from elements in order, as `frozenset(iterable)`
    /// does for a list or tuple.
    ///
    /// # Errors
    /// Raises a type error for an unhashable element.
    pub fn new(values: Vec<Value>, python: Python) -> Result<Self> {
        Self::from_source(Source::values(values), python)
    }

    /// Create a frozenset from an iterable, as `frozenset(iterable)` does. A
    /// frozenset argument is returned as is.
    ///
    /// # Errors
    /// Raises the errors of iterating `source`, and a type error for an
    /// unhashable element.
    pub fn from_source(source: Source, python: Python) -> Result<Self> {
        if let Source::FrozenSet(set) = source {
            return Ok(set);
        }
        let mut table = Table::default();
        table.update(source, python)?;
        Ok(Self::from_table(table))
    }

    /// The hash, which depends only on the elements, computed once.
    #[must_use]
    pub fn hash(&self) -> i64 {
        if let Some(hash) = self.0.hash.get() {
            return hash;
        }
        let hash = self.0.table.shared_hash();
        self.0.hash.set(Some(hash));
        hash
    }

    /// Return the frozenset itself, as `frozenset.copy` does.
    #[must_use]
    pub fn copy(&self) -> Self {
        self.clone()
    }

    pub(crate) fn take_unique(&mut self, out: &mut Vec<Value>) {
        if let Some(frozen) = Rc::get_mut(&mut self.0) {
            take_keys(&mut frozen.table.keys, out);
        }
    }
}

shared!(PyFrozenSet, FrozenSet, PyFrozenSet::from_table);

fn take_keys(keys: &mut HashTable<Key>, out: &mut Vec<Value>) {
    for Key(mut value) in keys.drain() {
        value::take_containers([&mut value], out);
    }
}

impl Drop for PySet {
    fn drop(&mut self) {
        if Rc::strong_count(&self.0) != 1 {
            return;
        }
        let mut values = Vec::new();
        self.take_unique(&mut values);
        value::release(values);
    }
}

impl Drop for PyFrozenSet {
    fn drop(&mut self) {
        if Rc::strong_count(&self.0) != 1 {
            return;
        }
        let mut values = Vec::new();
        self.take_unique(&mut values);
        value::release(values);
    }
}

// A pending comparison of two dict keys or set elements. Frozensets and
// tuples nest without bound, so the comparison keeps them on the heap.
enum Comparison {
    // Items from the index on.
    Tuple(PyTuple, PyTuple, usize),
    // Each element of `left` looked up in the set `right`, through the
    // buckets in `candidates` whose hash matches the current element.
    Subset {
        left: Vec<Value>,
        right: Value,
        index: usize,
        candidates: Option<vec::IntoIter<usize>>,
    },
}

enum Start {
    Equal(bool),
    Nested(Comparison),
}

enum Resume {
    Equal(bool),
    Compare(Value, Value),
}

fn table(set: &Value) -> TableRef<'_> {
    match set {
        Value::Set(set) => TableRef::Cell(set.0.borrow()),
        Value::FrozenSet(set) => TableRef::Plain(&set.0.table),
        _ => unreachable!("only sets have tables"),
    }
}

fn cached(set: &Value) -> Option<i64> {
    match set {
        Value::FrozenSet(set) => set.0.hash.get(),
        _ => None,
    }
}

fn start(a: &Value, b: &Value) -> Start {
    if compare::same(a, b) {
        return Start::Equal(true);
    }
    match (a, b) {
        (Value::Tuple(x), Value::Tuple(y)) if x.values().len() != y.values().len() => {
            Start::Equal(false)
        }
        (Value::Tuple(x), Value::Tuple(y)) => {
            Start::Nested(Comparison::Tuple(x.clone(), y.clone(), 0))
        }
        (Value::Set(_) | Value::FrozenSet(_), Value::Set(_) | Value::FrozenSet(_)) => {
            if let (Some(x), Some(y)) = (cached(a), cached(b))
                && x != y
            {
                return Start::Equal(false);
            }
            let (left, right) = (table(a), table(b));
            if left.len() != right.len() {
                return Start::Equal(false);
            }
            Start::Nested(Comparison::Subset {
                left: left.keys(),
                right: b.clone(),
                index: 0,
                candidates: None,
            })
        }
        _ => Start::Equal(compare::scalar_equal(a, b)),
    }
}

impl Comparison {
    // Continue with the result of the last comparison this one asked for.
    fn resume(&mut self, equal: Option<bool>) -> Resume {
        match self {
            Self::Tuple(left, right, index) => {
                if equal == Some(false) {
                    return Resume::Equal(false);
                }
                let i = *index;
                *index += 1;
                match (left.values().get(i), right.values().get(i)) {
                    (Some(a), Some(b)) => Resume::Compare(a.clone(), b.clone()),
                    _ => Resume::Equal(true),
                }
            }
            Self::Subset {
                left,
                right,
                index,
                candidates,
            } => {
                if equal == Some(true) {
                    *index += 1;
                    *candidates = None;
                }
                let Some(key) = left.get(*index) else {
                    return Resume::Equal(true);
                };
                let table = table(right);
                let candidates = candidates.get_or_insert_with(|| {
                    let hash = Key(key.clone()).shared_hash();
                    let found: Vec<usize> = table.keys.iter_hash_buckets(hash).collect();
                    found.into_iter()
                });
                match candidates.next() {
                    Some(bucket) => {
                        let stored = table.keys.get_bucket(bucket).expect("the bucket is full");
                        Resume::Compare(stored.0.clone(), key.clone())
                    }
                    None => Resume::Equal(false),
                }
            }
        }
    }
}

/// Compare two tuples or sets that may be dict keys or set elements, as `==`
/// does.
pub(crate) fn keys_equal(a: &Value, b: &Value) -> bool {
    let mut stack = Vec::new();
    let mut equal = match start(a, b) {
        Start::Equal(equal) => return equal,
        Start::Nested(comparison) => {
            stack.push(comparison);
            None
        }
    };
    loop {
        let Some(top) = stack.last_mut() else {
            return equal.expect("the outer comparison finished");
        };
        match top.resume(equal.take()) {
            Resume::Equal(result) => {
                stack.pop();
                equal = Some(result);
            }
            Resume::Compare(a, b) => match start(&a, &b) {
                Start::Equal(result) => equal = Some(result),
                Start::Nested(comparison) => stack.push(comparison),
            },
        }
    }
}

/// Compare two sets of either kind, as `==` does. Each element compares
/// through [`keys_equal`], so nesting stays on the heap.
pub(crate) fn equal(a: &Value, b: &Value) -> bool {
    if let (Some(x), Some(y)) = (cached(a), cached(b))
        && x != y
    {
        return false;
    }
    let (left, right) = (table(a), table(b));
    left.len() == right.len() && left.is_subset(&right)
}

/// An iterator over a set that detects size changes.
///
/// # Errors
/// Yields a runtime error when the set changed size since iteration began.
#[derive(Debug)]
pub struct SetIter {
    set: Option<Value>,
    bucket: usize,
    len: Option<usize>,
}

impl Iterator for SetIter {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        let found = {
            let set = self.set.as_ref()?;
            let table = table(set);
            if self.len != Some(table.len()) {
                self.len = None;
                return Some(Err(RuntimeError::new(
                    "RuntimeError: Set changed size during iteration",
                )));
            }
            let buckets = table.keys.num_buckets();
            let mut found = None;
            while self.bucket < buckets {
                let bucket = self.bucket;
                self.bucket += 1;
                if let Some(key) = table.keys.get_bucket(bucket) {
                    found = Some(key.0.clone());
                    break;
                }
            }
            found
        };
        if found.is_none() {
            self.set = None;
        }
        found.map(Ok)
    }
}

#[cfg(test)]
mod tests;
