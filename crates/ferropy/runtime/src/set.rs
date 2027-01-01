//! Python sets and frozensets on a native hash table. Python leaves their
//! iteration order unspecified, so they iterate in the table's own order.

use std::{
    cell::{Cell, Ref, RefCell},
    mem,
    ops::Deref,
    rc::Rc,
    result, vec,
};

use hashbrown::HashTable;
use num_bigint::BigInt;

use crate::{
    Exception, ExceptionKind, Generator, Iterable, PyDict, PyInt, PyList, PySlice, PyTuple, Result,
    Value, View,
    compare::{self, Order},
    hash,
    key::{self, Candidates, Key, Undecided},
    raise, value,
};

#[derive(Debug, Clone, Default)]
pub(crate) struct Table {
    keys: HashTable<Key>,
    // The bucket after the last one `pop` emptied, so that popping every
    // element scans the table once.
    finger: usize,
    // Counts the additions and removals of elements, which end any
    // iteration in progress.
    changes: u64,
}

impl Table {
    fn len(&self) -> usize {
        self.keys.len()
    }

    fn iter(&self) -> impl Iterator<Item = &Key> {
        self.keys.iter()
    }

    // The bucket that holds `key`.
    #[inline]
    fn find(&self, key: &Key) -> result::Result<Option<usize>, Undecided> {
        self.find_spread(key::spread(key.hash()), key)
    }

    // Find a key whose hash spreads to `spread`.
    #[inline]
    fn find_spread(&self, spread: u64, key: &Key) -> result::Result<Option<usize>, Undecided> {
        key::probe(|undecided| {
            self.keys
                .find_bucket_index(spread, |stored| stored.matches(key, undecided))
        })
    }

    // The elements with the hash of `key`, with their buckets.
    fn candidates(&self, key: &Key) -> Candidates {
        let keys = self
            .keys
            .iter_hash_buckets(key::spread(key.hash()))
            .filter_map(|bucket| Some((bucket, self.keys.get_bucket(bucket)?.clone())))
            .filter(|(_, stored)| stored.hash() == key.hash())
            .collect();
        Candidates {
            keys,
            changes: self.changes,
        }
    }

    // Add an element that the table lacks.
    fn insert(&mut self, key: Key) {
        self.insert_spread(key::spread(key.hash()), key);
    }

    fn insert_spread(&mut self, spread: u64, key: Key) {
        self.keys
            .insert_unique(spread, key, |key| key::spread(key.hash()));
        self.changes += 1;
    }

    fn take(&mut self, bucket: usize) -> Key {
        self.changes += 1;
        let entry = self
            .keys
            .get_bucket_entry(bucket)
            .expect("the bucket is full");
        entry.remove().0
    }

    fn pop(&mut self) -> Result<Value> {
        let buckets = self.keys.num_buckets();
        let found = (self.finger..buckets)
            .chain(0..self.finger)
            .find(|&i| self.keys.get_bucket(i).is_some());
        let Some(index) = found else {
            return Err(raise!(KeyError, "pop from an empty set"));
        };
        self.finger = index + 1;
        Ok(self.take(index).into_value())
    }

    // Empty the table and return what it held, for a caller to drop once it
    // no longer borrows the set.
    fn clear(&mut self) -> Self {
        let changes = self.changes + u64::from(self.len() > 0);
        let empty = Self {
            changes,
            ..Self::default()
        };
        mem::replace(self, empty)
    }

    // Keep only the elements of `subset`, as the objects `subset` holds. It
    // was taken from this table when `changes` was `since`. If the table
    // changed later, it can lack some of them. With every element kept, each
    // object is replaced in place, so the table does not change. An object
    // that only an `__eq__` could match stays, as Python leaves open which of
    // two equal objects a set holds. Return the elements it no longer holds,
    // for a caller to drop once it no longer borrows the set.
    fn keep(&mut self, mut subset: Table, since: u64) -> Table {
        if self.changes != since || subset.len() != self.len() {
            let changes = self.changes + 1;
            return mem::replace(self, Self { changes, ..subset });
        }
        for key in &mut subset.keys {
            if let Ok(Some(bucket)) = self.find(key) {
                let slot = self.keys.get_bucket_mut(bucket);
                mem::swap(slot.expect("the bucket is full"), key);
            }
        }
        subset
    }

    fn keys(&self) -> Vec<Value> {
        self.iter().map(|key| key.value().clone()).collect()
    }

    fn hashed_keys(&self) -> Vec<Key> {
        self.iter().cloned().collect()
    }

    fn hash(&self) -> i64 {
        let sum = self
            .iter()
            .fold(0_u64, |sum, key| sum.wrapping_add(key::spread(key.hash())));
        hash::combine(self.len(), sum)
    }
}

// An element that a set stores, adds, discards or looks up.
fn element(value: Value) -> Result<Key> {
    Key::stored(value, "a set element")
}

// An element hashed as `hash` does, which `intersection` reports plainly.
fn plain(value: Value) -> Result<Key> {
    Ok(Key::checked(value)?)
}

// A set looks up a set key as the equal frozenset.
fn lookup(value: &Value) -> Result<Key> {
    if let Value::Set(set) = value {
        let frozen = PyFrozenSet::from_table(set.0.borrow().clone());
        return plain(Value::FrozenSet(frozen));
    }
    element(value.clone())
}

/// The other operand of a set method.
pub enum Source {
    /// A `set`.
    Set(PySet),
    /// A `frozenset`.
    FrozenSet(PyFrozenSet),
    /// A `dict`, whose keys are its elements.
    Dict(PyDict),
    /// A `list`, whose items are its elements.
    List(PyList),
    /// A `tuple`, whose items are its elements.
    Tuple(PyTuple),
    /// An iterable whose pass starts once a method reaches it.
    Iterable(Iterable),
    /// A generator, which keeps its items when an error goes by, as an
    /// iterator object does.
    Generator(Generator),
    /// Any other iterable, consumed in order.
    Iter(Box<dyn Iterator<Item = Result<Value>>>),
}

// The pass of a call that keeps its iterable. The fields drop in order, so the
// iterator goes before the iterable, as in Python.
struct Reading {
    items: Generator,
    _iterable: Iterable,
}

impl Iterator for Reading {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Self::Item> {
        self.items.next()
    }
}

impl Source {
    /// Iterate over `values`, as Python iterates a tuple or string.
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
            Self::Dict(_)
            | Self::List(_)
            | Self::Tuple(_)
            | Self::Iterable(_)
            | Self::Generator(_)
            | Self::Iter(_) => None,
        }
    }

    fn id(&self) -> Option<*const ()> {
        match self {
            Self::Set(set) => Some(set.id()),
            Self::FrozenSet(set) => Some(set.id()),
            Self::Dict(_)
            | Self::List(_)
            | Self::Tuple(_)
            | Self::Iterable(_)
            | Self::Generator(_)
            | Self::Iter(_) => None,
        }
    }

    // The keys of a set or dict, which differ from each other and keep their
    // hashes. `None` answers for any other iterable.
    pub(crate) fn hashed_keys(&self) -> Option<Vec<Key>> {
        match self {
            Self::Dict(dict) => Some(dict.hashed_keys()),
            _ => self.table().map(|table| table.hashed_keys()),
        }
    }

    // The elements in order. The operand stays with the caller, because
    // dropping it can run `__del__`, which must not change the set until the
    // method has finished.
    pub(crate) fn iterate(&mut self) -> Box<dyn Iterator<Item = Result<Value>> + '_> {
        match self {
            Self::Set(set) => Box::new(set.0.borrow().keys().into_iter().map(Ok)),
            Self::FrozenSet(set) => Box::new(set.0.table.keys().into_iter().map(Ok)),
            Self::Dict(dict) => Box::new(dict.keys().into_iter().map(Ok)),
            Self::List(list) => Box::new(list.clone().into_iter().map(Ok)),
            Self::Tuple(tuple) => Box::new(tuple.clone().into_iter().map(Ok)),
            Self::Iterable(iterable) => Box::new(iterable.iter()),
            Self::Generator(generator) => Box::new(generator),
            Self::Iter(values) => Box::new(values),
        }
    }

    /// Start the pass of a call that reads the items before it returns. The
    /// pass keeps the iterable, as a Python call keeps its arguments. A set or
    /// dict that changes during the pass raises an error.
    ///
    /// # Errors
    ///
    /// Raises what an object's `__iter__` raises.
    pub fn start(self) -> Result<Box<dyn Iterator<Item = Result<Value>>>> {
        Ok(match self {
            Self::Set(set) => Box::new(set.into_iter()),
            Self::FrozenSet(set) => Box::new(set.into_iter()),
            Self::Dict(dict) => Box::new(dict.view(View::Keys)),
            Self::List(list) => Box::new(list.into_iter().map(Ok)),
            Self::Tuple(tuple) => Box::new(tuple.into_iter().map(Ok)),
            Self::Iterable(iterable) => Box::new(Reading {
                items: iterable.start()?,
                _iterable: iterable,
            }),
            Self::Generator(generator) => Box::new(generator),
            Self::Iter(values) => values,
        })
    }

    /// The items as a list, which for a list is the list itself.
    ///
    /// # Errors
    ///
    /// Raises what the iterable raises.
    pub fn into_list(self) -> Result<PyList> {
        match self {
            Self::List(list) => Ok(list),
            other => PyList::from_source(other),
        }
    }

    /// Start a pass over the items, as the built-in `iter` does. Release the
    /// iterable, and keep the items in a [`Generator`], which an error does not
    /// finish.
    ///
    /// # Errors
    ///
    /// Raises what an object's `__iter__` raises.
    pub fn pass(self) -> Result<Generator> {
        Ok(match self {
            Self::Generator(generator) => generator,
            Self::Iterable(iterable) => iterable.start()?,
            Self::Set(set) => Generator::container(&"set_iterator", set.into_iter()),
            Self::Dict(dict) => Generator::container(View::Keys.iterator(), dict.view(View::Keys)),
            other => {
                let class: &&str = match &other {
                    Self::List(_) => &"list_iterator",
                    Self::Tuple(_) => &"tuple_iterator",
                    Self::FrozenSet(_) => &"set_iterator",
                    _ => &"iterator",
                };
                Generator::new(class, other.start()?)
            }
        })
    }

    /// Turn a value of one of several iterable types into the source that
    /// the builtin iterates, as `set(value)` does.
    ///
    /// # Errors
    /// Raises a type error for a value that is not iterable.
    pub fn from_value(value: Value) -> Result<Self> {
        let type_name = value.type_name();
        let iterable = value
            .iterable()
            .map_err(|_| raise!(TypeError, "'{type_name}' object is not iterable"))?;
        Ok(iterable.into())
    }
}

impl From<Generator> for Source {
    fn from(generator: Generator) -> Self {
        Self::Generator(generator)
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

impl From<PyList> for Source {
    fn from(list: PyList) -> Self {
        Self::List(list)
    }
}

impl From<PyTuple> for Source {
    fn from(tuple: PyTuple) -> Self {
        Self::Tuple(tuple)
    }
}

impl From<PyDict> for Source {
    fn from(dict: PyDict) -> Self {
        Self::Dict(dict)
    }
}

impl From<crate::PyRange> for Source {
    fn from(range: crate::PyRange) -> Self {
        Self::Iterable(range.into())
    }
}

impl From<crate::PyDictView> for Source {
    fn from(view: crate::PyDictView) -> Self {
        Self::Iterable(view.into())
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

// Find the bucket that holds `key`, without a borrow while an `__eq__` runs.
#[inline]
fn find<T: Deref<Target = Table>>(table: impl Fn() -> T, key: &Key) -> Result<Option<usize>> {
    if let Ok(found) = table().find(key) {
        return Ok(found);
    }
    let probe = || {
        let table = table();
        table.find(key).map_err(|Undecided| table.candidates(key))
    };
    key::find(key, probe, || table().changes)
}

// An operand with a fast membership test. Both kinds of set and the keys of a
// dict have one.
impl Source {
    fn has(&self, key: &Key) -> Result<bool> {
        match self {
            Self::Set(set) => set.has(key),
            Self::FrozenSet(set) => set.has(key),
            Self::Dict(dict) => dict.has(key),
            Self::List(_)
            | Self::Tuple(_)
            | Self::Iterable(_)
            | Self::Generator(_)
            | Self::Iter(_) => {
                unreachable!("only sets and dicts look up keys")
            }
        }
    }

    // Report whether the operand has no table, so that its elements are
    // iterated, which can run user code.
    fn iterates(&self) -> bool {
        matches!(
            self,
            Self::List(_) | Self::Tuple(_) | Self::Iterable(_) | Self::Generator(_) | Self::Iter(_)
        )
    }

    // Test membership unless an `__eq__` has to decide.
    fn probe(&self, key: &Key) -> result::Result<bool, Undecided> {
        if let Self::Dict(dict) = self {
            return dict.probe(key);
        }
        Ok(self.sized().find(key)?.is_some())
    }

    // The elements to visit while an `__eq__` can change the operand. One that
    // it has removed by then is left out, as in the iterations of `CPython`.
    fn remaining(&self) -> impl Iterator<Item = Key> + '_ {
        let keys = match self {
            Self::Dict(dict) => dict.hashed_keys(),
            _ => self.sized().hashed_keys(),
        };
        keys.into_iter().filter(|key| self.holds(key))
    }

    // Report whether `key`, which was an element, still is one. An equal
    // object that has replaced it does not count if only an `__eq__` can tell.
    fn holds(&self, key: &Key) -> bool {
        matches!(self.probe(key), Ok(true))
    }

    fn sized(&self) -> TableRef<'_> {
        self.table().expect("a set has a table")
    }
}

// The algorithms below borrow a set while they iterate over it only as long as
// no `__eq__` has to run. If one does, they start over with the `remaining`
// elements and borrow nothing.

// Collect the elements of `from` whose presence in `within` is `present`.
fn select(from: &Source, within: &Source, present: bool) -> Result<PySet> {
    let decided = || {
        let mut result = Table::default();
        for key in from.sized().iter() {
            if within.probe(key)? == present {
                result.insert(key.clone());
            }
        }
        Ok::<_, Undecided>(result)
    };
    if let Ok(result) = decided() {
        return Ok(PySet::wrap(result));
    }
    let mut result = Table::default();
    for key in from.remaining() {
        if within.has(&key)? == present {
            result.insert(key);
        }
    }
    Ok(PySet::wrap(result))
}

// Decide `all` unless an `__eq__` has to.
fn probe_all(from: &Source, within: &Source, present: bool) -> result::Result<bool, Undecided> {
    for key in from.sized().iter() {
        if within.probe(key)? != present {
            return Ok(false);
        }
    }
    Ok(true)
}

// Report whether each element of `from` has the presence `present` in `within`.
fn all(from: &Source, within: &Source, present: bool) -> Result<bool> {
    if let Ok(all) = probe_all(from, within, present) {
        return Ok(all);
    }
    for key in from.remaining() {
        if within.has(&key)? != present {
            return Ok(false);
        }
    }
    Ok(true)
}

fn smaller_first<'a>(so: &'a Source, other: &'a Source) -> (&'a Source, &'a Source) {
    if other.sized().len() > so.sized().len() {
        (so, other)
    } else {
        (other, so)
    }
}

// An iterable operand is consumed only until every element of `so` has
// been found, so later elements are neither hashed nor iterated.
fn intersection(so: &Source, other: &mut Source) -> Result<PySet> {
    if so.id() == other.id() {
        return Ok(PySet::wrap(so.sized().clone()));
    }
    if other.table().is_some() {
        let (small, large) = smaller_first(so, other);
        return select(small, large, true);
    }
    let result = PySet::new();
    for value in other.iterate() {
        let key = plain(value?)?;
        if so.has(&key)? {
            result.insert(key)?;
            if result.len() >= so.sized().len() {
                break;
            }
        }
    }
    Ok(result)
}

fn intersection_multi(so: &Source, others: &mut [Source]) -> Result<PySet> {
    let mut others = others.iter_mut();
    let Some(first) = others.next() else {
        return Ok(PySet::wrap(so.sized().clone()));
    };
    let mut result = intersection(so, first)?;
    for other in others {
        result = intersection(&result.into(), other)?;
    }
    Ok(result)
}

fn difference(so: &Source, other: &mut Source) -> Result<PySet> {
    if other.iterates() {
        let result = PySet::wrap(so.sized().clone());
        result.remove_all(other)?;
        return Ok(result);
    }
    select(so, other, false)
}

fn difference_multi(so: &Source, others: &mut [Source]) -> Result<PySet> {
    let mut others = others.iter_mut();
    let Some(first) = others.next() else {
        return Ok(PySet::wrap(so.sized().clone()));
    };
    let result = difference(so, first)?;
    for other in others {
        result.remove_all(other)?;
    }
    Ok(result)
}

fn symmetric_difference(so: &Source, other: &mut Source) -> Result<PySet> {
    let result = PySet::new();
    result.add_all(other)?;
    result.toggle(so.remaining())?;
    Ok(result)
}

fn union(so: &Source, others: &mut [Source]) -> Result<PySet> {
    let result = PySet::wrap(so.sized().clone());
    for other in others {
        if so.id() != other.id() {
            result.add_all(other)?;
        }
    }
    Ok(result)
}

fn contained(so: &Source, other: &Source) -> Result<bool> {
    Ok(so.sized().len() <= other.sized().len() && all(so, other, true)?)
}

// `issubset` of an iterable intersects with it, as `CPython` does from 3.12,
// so it stops once it has found every element.
fn is_subset(so: &Source, other: &mut Source) -> Result<bool> {
    if other.table().is_some() {
        return contained(so, other);
    }
    let found = intersection(so, other)?;
    Ok(found.len() == so.sized().len())
}

fn is_superset(so: &Source, other: &mut Source) -> Result<bool> {
    if other.table().is_some() {
        return contained(other, so);
    }
    for value in other.iterate() {
        if !so.has(&element(value?)?)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn is_disjoint(so: &Source, other: &mut Source) -> Result<bool> {
    if so.id() == other.id() {
        return Ok(so.sized().len() == 0);
    }
    if other.table().is_some() {
        let (small, large) = smaller_first(so, other);
        return all(small, large, false);
    }
    for value in other.iterate() {
        if so.has(&element(value?)?)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn length(len: usize) -> PyInt {
    BigInt::from(len).into()
}

/// A Python `set`. Cloning the handle aliases the same set.
///
/// Methods that look up an element also raise what a `__hash__` or `__eq__`
/// raises.
#[derive(Debug, Clone, Default)]
pub struct PySet(Rc<RefCell<Table>>);

/// A Python `frozenset`, which caches its hash once computed.
///
/// Methods that look up an element also raise what a `__hash__` or `__eq__`
/// raises.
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
            pub fn contains(&self, key: &Value) -> Result<bool> {
                let key = lookup(key)?;
                self.has(&key)
            }

            fn find(&self, key: &Key) -> Result<Option<usize>> {
                find(|| self.table(), key)
            }

            fn has(&self, key: &Key) -> Result<bool> {
                Ok(self.find(key)?.is_some())
            }

            fn source(&self) -> Source {
                self.clone().into()
            }

            /// Return the elements of the receiver and every other, as
            /// `union` does.
            ///
            /// # Errors
            /// Raises the errors of iterating an operand, and a type error for
            /// an unhashable element.
            pub fn union(&self, others: &mut [Source]) -> Result<Self> {
                union(&self.source(), others).map($wrap)
            }

            /// Return the elements in the receiver and every other, as
            /// `intersection` does.
            ///
            /// # Errors
            /// Raises the errors of iterating an operand, and a type error for
            /// an unhashable element.
            pub fn intersection(&self, others: &mut [Source]) -> Result<Self> {
                intersection_multi(&self.source(), others).map($wrap)
            }

            /// Return the elements in the receiver and no other, as
            /// `difference` does.
            ///
            /// # Errors
            /// Raises the errors of iterating an operand, and a type error for
            /// an unhashable element.
            pub fn difference(&self, others: &mut [Source]) -> Result<Self> {
                difference_multi(&self.source(), others).map($wrap)
            }

            /// Return the elements in exactly one operand, as
            /// `symmetric_difference` does.
            ///
            /// # Errors
            /// Raises the errors of iterating `other`, and a type error for an
            /// unhashable element.
            pub fn symmetric_difference(&self, mut other: Source) -> Result<Self> {
                symmetric_difference(&self.source(), &mut other).map($wrap)
            }

            /// Report whether every element is in `other`, as `issubset` does.
            ///
            /// # Errors
            /// Raises the errors of iterating `other`, and a type error for an
            /// unhashable element.
            pub fn is_subset(&self, mut other: Source) -> Result<bool> {
                is_subset(&self.source(), &mut other)
            }

            /// Report whether every element of `other` is in the receiver, as
            /// `issuperset` does.
            ///
            /// # Errors
            /// Raises the errors of iterating `other`, and a type error for an
            /// unhashable element.
            pub fn is_superset(&self, mut other: Source) -> Result<bool> {
                is_superset(&self.source(), &mut other)
            }

            /// Report whether no element is in `other`, as `isdisjoint` does.
            ///
            /// # Errors
            /// Raises the errors of iterating `other`, and a type error for an
            /// unhashable element.
            pub fn is_disjoint(&self, mut other: Source) -> Result<bool> {
                is_disjoint(&self.source(), &mut other)
            }

            /// Compare with another set, as `==` does.
            ///
            /// # Errors
            /// Raises what an `__eq__` raises.
            pub fn equals(&self, other: &Source) -> Result<bool> {
                let same = self.len() == other.sized().len();
                Ok(same && all(&self.source(), other, true)?)
            }

            /// Report whether the receiver is a proper subset of `other`, as
            /// `<` does.
            ///
            /// # Errors
            /// Raises what an `__eq__` raises.
            pub fn less(&self, other: &Source) -> Result<bool> {
                let smaller = self.len() < other.sized().len();
                Ok(smaller && all(&self.source(), other, true)?)
            }

            /// Report whether the receiver is a proper superset of `other`, as
            /// `>` does.
            ///
            /// # Errors
            /// Raises what an `__eq__` raises.
            pub fn greater(&self, other: &Source) -> Result<bool> {
                let larger = self.len() > other.sized().len();
                Ok(larger && all(other, &self.source(), true)?)
            }

            /// Format the set as Python's `str` and `repr` do.
            ///
            /// # Errors
            /// Raises a value error for an integer with more than 4300 digits.
            pub fn to_str(&self) -> Result<String> {
                Value::from(self.clone()).repr()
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
                let changes = self.table().changes;
                SetIter {
                    set: Some(Value::from(self)),
                    bucket: 0,
                    changes,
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

    fn into_table(self) -> Table {
        self.0.take()
    }

    /// Create a set from elements in order, as a set display does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable element.
    pub fn from_values(values: Vec<Value>) -> Result<Self> {
        let set = Self::new();
        for value in values {
            set.add(value)?;
        }
        Ok(set)
    }

    /// Create a set from an iterable, as `set(iterable)` does.
    ///
    /// # Errors
    /// Raises the errors of iterating `source`, and a type error for an
    /// unhashable element.
    pub fn from_source(mut source: Source) -> Result<Self> {
        let set = Self::new();
        set.add_all(&mut source)?;
        Ok(set)
    }

    /// Add an element, as `set.add` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable element.
    pub fn add(&self, value: Value) -> Result<()> {
        self.insert(element(value)?)
    }

    fn insert(&self, key: Key) -> Result<()> {
        let mut table = self.0.borrow_mut();
        let spread = key::spread(key.hash());
        match table.find_spread(spread, &key) {
            Ok(Some(_)) => {
                // Dropping the key can run `__del__`.
                drop(table);
                return Ok(());
            }
            Ok(None) => {
                table.insert_spread(spread, key);
                return Ok(());
            }
            Err(Undecided) => drop(table),
        }
        if self.find(&key)?.is_none() {
            self.0.borrow_mut().insert(key);
        }
        Ok(())
    }

    // Remove an element and return the object that the set held.
    fn take(&self, key: &Key) -> Result<Option<Key>> {
        let found = self.find(key)?;
        Ok(found.map(|bucket| self.0.borrow_mut().take(bucket)))
    }

    // Add the elements of `other`, which can iterate over the set itself.
    fn add_all(&self, other: &mut Source) -> Result<()> {
        if other.id() == Some(self.id()) {
            return Ok(());
        }
        if let Some(table) = other.table() {
            let mut so = self.0.borrow_mut();
            // The elements of a set differ from each other.
            if so.len() == 0 && table.len() > 0 {
                let changes = so.changes + 1;
                *so = Table {
                    changes,
                    ..table.clone()
                };
                return Ok(());
            }
            let mut decided = || {
                for key in table.iter() {
                    if so.find(key)?.is_none() {
                        so.insert(key.clone());
                    }
                }
                Ok::<(), Undecided>(())
            };
            if decided().is_ok() {
                return Ok(());
            }
        }
        if other.iterates() {
            for value in other.iterate() {
                self.add(value?)?;
            }
            return Ok(());
        }
        for key in other.remaining() {
            self.insert(key)?;
        }
        Ok(())
    }

    // Remove the elements of another set until an `__eq__` has to decide.
    fn remove_decided(&self, other: &Source) -> result::Result<(), Undecided> {
        // Elements drop once nothing is borrowed.
        let mut removed = Vec::new();
        let mut so = self.0.borrow_mut();
        for key in other.sized().iter() {
            if let Some(bucket) = so.find(key)? {
                removed.push(so.take(bucket));
            }
        }
        Ok(())
    }

    // Remove the elements of `other`.
    fn remove_all(&self, other: &mut Source) -> Result<()> {
        if other.id() == Some(self.id()) {
            self.clear();
            return Ok(());
        }
        if other.table().is_some() {
            if self.remove_decided(other).is_ok() {
                return Ok(());
            }
            for key in other.remaining() {
                self.take(&key)?;
            }
            return Ok(());
        }
        for value in other.iterate() {
            self.take(&element(value?)?)?;
        }
        Ok(())
    }

    // Toggle each key: remove it if present, add it otherwise.
    fn toggle(&self, keys: impl IntoIterator<Item = Key>) -> Result<()> {
        for key in keys {
            if self.take(&key)?.is_none() {
                self.0.borrow_mut().insert(key);
            }
        }
        Ok(())
    }

    /// Add the elements of every other, as `set.update` and `|=` do.
    ///
    /// # Errors
    /// Raises the errors of iterating an operand, and a type error for an
    /// unhashable element.
    pub fn update(&self, others: &mut [Source]) -> Result<()> {
        others.iter_mut().try_for_each(|other| self.add_all(other))
    }

    /// Keep only the elements in every other, as `intersection_update` and
    /// `&=` do.
    ///
    /// # Errors
    /// Raises the errors of iterating an operand, and a type error for an
    /// unhashable element.
    pub fn intersection_update(&self, others: &mut [Source]) -> Result<()> {
        let since = self.table().changes;
        let result = intersection_multi(&self.source(), others)?.into_table();
        let _removed = self.0.borrow_mut().keep(result, since);
        Ok(())
    }

    /// Remove the elements of every other, as `difference_update` and `-=`
    /// do.
    ///
    /// # Errors
    /// Raises the errors of iterating an operand, and a type error for an
    /// unhashable element.
    pub fn difference_update(&self, others: &mut [Source]) -> Result<()> {
        others
            .iter_mut()
            .try_for_each(|other| self.remove_all(other))
    }

    /// Keep the elements in exactly one operand, as
    /// `symmetric_difference_update` and `^=` do.
    ///
    /// # Errors
    /// Raises the errors of iterating `other`, and a type error for an
    /// unhashable element.
    pub fn symmetric_difference_update(&self, mut other: Source) -> Result<()> {
        if other.id() == Some(self.id()) {
            self.clear();
            return Ok(());
        }
        if !other.iterates() {
            return self.toggle(other.remaining());
        }
        // Collect `other` first, since an iterable may iterate the receiver.
        let others = Self::new();
        others.add_all(&mut other)?;
        self.toggle(others.into_table().keys)
    }

    /// Remove an element if present, as `set.discard` does.
    ///
    /// # Errors
    /// Raises a type error for an unhashable element.
    pub fn discard(&self, key: &Value) -> Result<()> {
        self.take(&lookup(key)?)?;
        Ok(())
    }

    /// Remove an element, as `set.remove` does.
    ///
    /// # Errors
    /// Raises a key error for a missing element and a type error for an
    /// unhashable one.
    pub fn remove(&self, key: &Value) -> Result<()> {
        match self.take(&lookup(key)?)? {
            Some(_) => Ok(()),
            None => Err(Exception::raised(ExceptionKind::KeyError, [key.clone()])),
        }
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
        let _removed = self.0.borrow_mut().clear();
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

shared!(PySet, Set, |set| set);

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
    pub fn new(values: Vec<Value>) -> Result<Self> {
        Self::from_source(Source::values(values))
    }

    /// Create a frozenset from an iterable, as `frozenset(iterable)` does. A
    /// frozenset argument is returned as is.
    ///
    /// # Errors
    /// Raises the errors of iterating `source`, and a type error for an
    /// unhashable element.
    pub fn from_source(mut source: Source) -> Result<Self> {
        if let Source::FrozenSet(set) = source {
            return Ok(set);
        }
        let set = PySet::new();
        set.add_all(&mut source)?;
        Ok(Self::from_table(set.into_table()))
    }

    /// The hash, which depends only on the elements, computed once.
    #[must_use]
    pub fn hash(&self) -> i64 {
        if let Some(hash) = self.0.hash.get() {
            return hash;
        }
        let hash = self.0.table.hash();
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

shared!(PyFrozenSet, FrozenSet, |set| PyFrozenSet::from_table(
    set.into_table()
));

fn take_keys(keys: &mut HashTable<Key>, out: &mut Vec<Value>) {
    for key in keys.drain() {
        let mut value = key.into_value();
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
    Slice(PySlice, PySlice, usize),
    // Each element of `left` looked up in the set `right`, through the
    // buckets in `candidates` whose hash matches the current element.
    Subset {
        left: Vec<Key>,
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

// Start a comparison, or return `None` if an `__eq__` has to decide it.
fn start(a: &Value, b: &Value) -> Option<Start> {
    if compare::same(a, b) {
        return Some(Start::Equal(true));
    }
    Some(match (a, b) {
        (Value::Tuple(x), Value::Tuple(y)) if x.values().len() != y.values().len() => {
            Start::Equal(false)
        }
        (Value::Tuple(x), Value::Tuple(y)) => {
            Start::Nested(Comparison::Tuple(x.clone(), y.clone(), 0))
        }
        (Value::Slice(x), Value::Slice(y)) => {
            Start::Nested(Comparison::Slice(x.clone(), y.clone(), 0))
        }
        (Value::Set(_) | Value::FrozenSet(_), Value::Set(_) | Value::FrozenSet(_)) => {
            if let (Some(x), Some(y)) = (cached(a), cached(b))
                && x != y
            {
                return Some(Start::Equal(false));
            }
            let (left, right) = (table(a), table(b));
            if left.len() != right.len() {
                return Some(Start::Equal(false));
            }
            Start::Nested(Comparison::Subset {
                left: left.hashed_keys(),
                right: b.clone(),
                index: 0,
                candidates: None,
            })
        }
        _ => Start::Equal(compare::simple_equal(a, b)?),
    })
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
            Self::Slice(left, right, index) => {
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
                    let hash = key::spread(key.hash());
                    let found: Vec<usize> = table.keys.iter_hash_buckets(hash).collect();
                    found.into_iter()
                });
                match candidates.next() {
                    Some(bucket) => {
                        let stored = table.keys.get_bucket(bucket).expect("the bucket is full");
                        Resume::Compare(stored.value().clone(), key.value().clone())
                    }
                    None => Resume::Equal(false),
                }
            }
        }
    }
}

/// Compare two tuples or sets that may be dict keys or set elements, as `==`
/// does, or return `None` if an `__eq__` has to decide.
pub(crate) fn keys_equal(a: &Value, b: &Value) -> Option<bool> {
    let mut stack = Vec::new();
    let mut equal = match start(a, b)? {
        Start::Equal(equal) => return Some(equal),
        Start::Nested(comparison) => {
            stack.push(comparison);
            None
        }
    };
    loop {
        let Some(top) = stack.last_mut() else {
            return equal;
        };
        match top.resume(equal.take()) {
            Resume::Equal(result) => {
                stack.pop();
                equal = Some(result);
            }
            Resume::Compare(a, b) => match start(&a, &b)? {
                Start::Equal(result) => equal = Some(result),
                Start::Nested(comparison) => stack.push(comparison),
            },
        }
    }
}

/// Order two sets of either kind by inclusion, as `<`, `<=`, `>` and `>=` do.
///
/// # Errors
/// Raises what an `__eq__` raises.
pub(crate) fn order(a: &Value, b: &Value, op: Order) -> Result<bool> {
    let (a, b) = (source(a), source(b));
    let (small, large) = match op {
        Order::Lt | Order::Le => (a, b),
        Order::Gt | Order::Ge => (b, a),
    };
    let proper = matches!(op, Order::Lt | Order::Gt);
    if proper && small.sized().len() == large.sized().len() {
        return Ok(false);
    }
    contained(&small, &large)
}

/// Compare two sets of either kind, as `==` does, or return `None` if an
/// `__eq__` has to decide or, without `probe`, if the elements do.
pub(crate) fn equal(a: &Value, b: &Value, probe: bool) -> Option<bool> {
    if let (Some(x), Some(y)) = (cached(a), cached(b))
        && x != y
    {
        return Some(false);
    }
    let (left, right) = (source(a), source(b));
    if left.sized().len() != right.sized().len() {
        return Some(false);
    }
    if probe {
        probe_all(&left, &right, true).ok()
    } else {
        None
    }
}

fn source(set: &Value) -> Source {
    match set {
        Value::Set(set) => set.source(),
        Value::FrozenSet(set) => set.source(),
        _ => unreachable!("only sets have tables"),
    }
}

/// What a [`Search`] needs next.
pub(crate) enum Found {
    /// The comparison of a stored element with the one to find.
    Candidate(Value, Value),
    /// Every element has an equal one.
    All,
    /// An element has none.
    Missing,
}

/// A comparison of two sets of one size, which looks up each element of the
/// left set in the right one. The caller compares the candidates, so that
/// nested sets do not nest calls.
pub(crate) struct Search {
    left: Source,
    // The elements of `left` still to look up.
    rest: vec::IntoIter<Key>,
    right: Value,
    // The element to find.
    key: Option<Key>,
    // For `key`, once its lookup has started.
    candidates: Option<vec::IntoIter<(usize, Key)>>,
    changes: u64,
}

impl Search {
    pub(crate) fn new(left: &Value, right: &Value) -> Self {
        Self {
            left: source(left),
            rest: table(left).hashed_keys().into_iter(),
            right: right.clone(),
            key: None,
            candidates: None,
            changes: 0,
        }
    }

    /// Continue with the result of comparing the last candidate. As in
    /// [`key::find`], a lookup starts again if an `__eq__` changed the set.
    pub(crate) fn resume(&mut self, equal: bool) -> Found {
        let changed = table(&self.right).changes != self.changes;
        if self.candidates.is_some() && (changed || equal) {
            // Dropping these can run `__del__`, so nothing is borrowed.
            self.candidates = None;
            if !changed {
                self.key = None;
            }
        }
        if self.key.is_none() {
            self.key = self.rest.by_ref().find(|key| self.left.holds(key));
        }
        let Some(key) = &self.key else {
            return Found::All;
        };
        let candidates = self.candidates.get_or_insert_with(|| {
            let Candidates { keys, changes } = table(&self.right).candidates(key);
            self.changes = changes;
            keys.into_iter()
        });
        match candidates.next() {
            Some((_, stored)) => Found::Candidate(stored.into_value(), key.value().clone()),
            None => Found::Missing,
        }
    }
}

/// An iterator over a set that detects changes to its elements.
///
/// # Errors
/// Yields a runtime error at the first step after an element was added to
/// or removed from the set, even if its size is unchanged.
#[derive(Debug)]
pub struct SetIter {
    // None once the iteration has ended.
    set: Option<Value>,
    bucket: usize,
    changes: u64,
}

impl Iterator for SetIter {
    type Item = Result<Value>;

    fn next(&mut self) -> Option<Result<Value>> {
        let found = {
            let set = self.set.as_ref()?;
            let table = table(set);
            if table.changes != self.changes {
                return Some(Err(raise!(RuntimeError, "set changed during iteration")));
            }
            let buckets = table.keys.num_buckets();
            let mut found = None;
            while self.bucket < buckets {
                let bucket = self.bucket;
                self.bucket += 1;
                if let Some(key) = table.keys.get_bucket(bucket) {
                    found = Some(key.value().clone());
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
